//! Single-owner local theme loader. The render thread releases the old
//! textures only after the archive has been read, validated and persisted.
use super::{
    startup::{PreparedTheme, StartupError},
    storage::{DevfileMountGuard, FatStorage},
    theme,
    worker_slot::{JoinFailure, WorkerSlot},
};
use crate::catalog::CatalogStorage as _;
use alloc::string::String;
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{addr_of_mut, null_mut},
    sync::atomic::{AtomicU8, Ordering},
};
use ogc_lwp::ThreadHandle;

const IDLE: u8 = 0;
const READING: u8 = 1;
const AWAIT_RELEASE: u8 = 2;
const DECODING: u8 = 3;
const READY: u8 = 4;
const JOIN_FAILED: u8 = 5;
const STACK_SIZE: usize = 64 * 1024;

struct Request {
    storage: FatStorage,
    path: String,
    size: usize,
    widescreen: bool,
}
type Output = (FatStorage, Result<PreparedTheme, StartupError>);

#[repr(align(32))]
struct Stack([u8; STACK_SIZE]);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static mut STACK: Stack = Stack([0; STACK_SIZE]);
static mut INPUT: MaybeUninit<Request> = MaybeUninit::uninit();
static mut OUTPUT: MaybeUninit<Output> = MaybeUninit::uninit();

pub(super) struct ThemeJob {
    thread: WorkerSlot<ThreadHandle>,
    _gate: DevfileMountGuard<'static>,
}

impl ThemeJob {
    pub(super) fn start(
        storage: FatStorage,
        path: String,
        size: usize,
        widescreen: bool,
        gate: DevfileMountGuard<'static>,
    ) -> Result<Self, (FatStorage, StartupError)> {
        if STATE.compare_exchange(IDLE, READING, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Err((storage, StartupError::StorageScanPending));
        }
        // SAFETY: one caller owns READING; the worker exclusively takes INPUT.
        unsafe { addr_of_mut!(INPUT).write(MaybeUninit::new(Request { storage, path, size, widescreen })) };
        let mut raw = ogc_lwp::sys::LWP_THREAD_NULL;
        match unsafe {
            ThreadHandle::create(&mut raw, Some(worker), null_mut(), addr_of_mut!(STACK.0).cast(),
                STACK_SIZE as u32, 62)
        } {
            Ok(thread) => Ok(Self { thread: WorkerSlot::new(Some(thread)), _gate: gate }),
            Err(error) => {
                let input = unsafe { addr_of_mut!(INPUT).read().assume_init() };
                STATE.store(IDLE, Ordering::Release);
                Err((input.storage, StartupError::ScanWorker(error)))
            }
        }
    }

    pub(super) fn awaiting_release(&self) -> bool {
        STATE.load(Ordering::Acquire) == AWAIT_RELEASE
    }

    pub(super) fn allow_decode(&self) {
        STATE.store(DECODING, Ordering::Release);
    }

    pub(super) fn failure(&self) -> Option<(&'static str, Option<i32>)> {
        self.thread.held("theme loader")
    }

    pub(super) fn poll(&mut self) -> Option<Result<Output, StartupError>> {
        if STATE.load(Ordering::Acquire) != READY {
            return None;
        }
        match self.thread.join_ready(|thread| thread.join().map(|_| ())) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(failure) => {
                // Do not return the adapter or permit a second worker/handoff.
                STATE.store(JOIN_FAILED, Ordering::Release);
                return Some(Err(match failure {
                    JoinFailure::Failed(code) => StartupError::ScanWorker(code),
                    JoinFailure::MissingWorker => StartupError::MissingThemeWorker,
                }));
            }
        }
        let result = unsafe { addr_of_mut!(OUTPUT).read().assume_init() };
        STATE.store(IDLE, Ordering::Release);
        Some(Ok(result))
    }
}

unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
    let mut input = unsafe { addr_of_mut!(INPUT).read().assume_init() };
    let result = (|| {
        let archive = input.storage.read_file(&input.path, input.size)
            .map_err(StartupError::Storage)?.ok_or(StartupError::MissingExecutable)?;
        if archive.len() != input.size {
            return Err(StartupError::MissingExecutable);
        }
        let package = crate::theme::ThemePackage::parse(&archive).map_err(StartupError::Theme)?;
        theme::save(&archive).map_err(StartupError::ThemeStorage)?;
        // Keep heap peak at one set of textures. No GX calls on this worker.
        STATE.store(AWAIT_RELEASE, Ordering::Release);
        while STATE.load(Ordering::Acquire) == AWAIT_RELEASE {
            ogc_lwp::sys::sleep_ticks((ogc_lwp::sys::TICKS_PER_SECOND / 1_000).max(1));
        }
        let textures = theme::ThemeTextures::load_for_viewport(Some((&package, &archive)), input.widescreen);
        Ok(PreparedTheme { metadata: package.metadata, textures })
    })();
    unsafe { addr_of_mut!(OUTPUT).write(MaybeUninit::new((input.storage, result))) };
    STATE.store(READY, Ordering::Release);
    null_mut()
}
