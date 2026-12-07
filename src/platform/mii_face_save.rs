//! Single-owner SD transaction worker. The HOME loop keeps presenting while
//! the IOS/FAT calls complete; only the worker owns the mounted adapter.
use super::storage::{FatStorage, StorageError};
use crate::{
    mii_face_install::{self, Error, Outcome},
    mii_native::Resource,
};
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{addr_of_mut, null_mut},
    sync::atomic::{AtomicU8, Ordering},
};
use ogc_lwp::ThreadHandle;

type Saved = Result<(Outcome, Resource), Error<StorageError>>;
type ResultSlot = (FatStorage, Saved);
const IDLE: u8 = 0;
const ACTIVE: u8 = 1;
const READY: u8 = 2;
const STACK_SIZE: usize = 64 * 1024;

#[repr(align(32))]
struct Stack([u8; STACK_SIZE]);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static mut STACK: Stack = Stack([0; STACK_SIZE]);
static mut INPUT: MaybeUninit<FatStorage> = MaybeUninit::uninit();
static mut RESULT: MaybeUninit<ResultSlot> = MaybeUninit::uninit();

pub struct FaceSaveJob(ThreadHandle);

impl FaceSaveJob {
    pub(super) fn start(storage: FatStorage) -> Result<Self, FatStorage> {
        if STATE
            .compare_exchange(IDLE, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(storage);
        }
        // SAFETY: only this caller owns the ACTIVE transition and storage.
        // The worker exclusively reads INPUT and writes RESULT.
        unsafe {
            addr_of_mut!(INPUT).write(MaybeUninit::new(storage));
        }
        let mut raw = ogc_lwp::sys::LWP_THREAD_NULL;
        let thread = unsafe {
            ThreadHandle::create(
                &mut raw,
                Some(worker),
                null_mut(),
                addr_of_mut!(STACK.0).cast(),
                STACK_SIZE as u32,
                45,
            )
        };
        match thread {
            Ok(thread) => Ok(Self(thread)),
            Err(_) => {
                // No thread was created, so the input still belongs to us.
                let storage = unsafe { addr_of_mut!(INPUT).read().assume_init() };
                STATE.store(IDLE, Ordering::Release);
                Err(storage)
            }
        }
    }

    pub fn ready(&self) -> bool {
        STATE.load(Ordering::Acquire) == READY
    }

    pub(super) fn finish(self) -> Option<ResultSlot> {
        // Never reuse the worker stack until the worker has actually exited.
        if self.0.join().is_err() || !self.ready() {
            return None;
        }
        let result = unsafe { addr_of_mut!(RESULT).read().assume_init() };
        STATE.store(IDLE, Ordering::Release);
        Some(result)
    }
}

unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
    let mut storage = unsafe { addr_of_mut!(INPUT).read().assume_init() };
    let result = mii_face_install::save(&mut storage).map(|(outcome, mut resource)| {
        super::mii_native::load_sd_assets(&mut resource, &mut storage);
        (outcome, resource)
    });
    unsafe {
        addr_of_mut!(RESULT).write(MaybeUninit::new((storage, result)));
    }
    STATE.store(READY, Ordering::Release);
    null_mut()
}
