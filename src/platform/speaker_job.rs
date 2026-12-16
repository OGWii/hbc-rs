//! The worker reads and filters media. Only the HOME thread starts WPAD.
use super::{
    storage::{DevfileMountGuard, FatStorage, StorageError, Volume},
    worker_slot::WorkerSlot,
};
use crate::{
    catalog::CatalogStorage,
    remote_speaker::{
        self, TestFormat,
        work::{self, Delivery, Source},
    },
};
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{addr_of_mut, null_mut},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
use ogc_controller::ControllerId;
use ogc_lwp::ThreadHandle;

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const READY: u8 = 2;
const STACK_SIZE: usize = 64 * 1024;
const PATH: &str = "speaker.wav";
const MAX_BYTES: usize = 12 * 1024 * 1024;
pub(super) type Mounted = Option<(Volume, FatStorage)>;
pub(super) type Encoded = Result<Vec<u8>, &'static str>;
type Output = (Mounted, Encoded);

struct Request {
    active: Mounted,
    volume: u8,
}

#[repr(align(32))]
struct Stack([u8; STACK_SIZE]);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static CANCEL: AtomicBool = AtomicBool::new(false);
static mut STACK: Stack = Stack([0; STACK_SIZE]);
static mut INPUT: MaybeUninit<Request> = MaybeUninit::uninit();
static mut OUTPUT: MaybeUninit<Output> = MaybeUninit::uninit();

pub(super) struct SpeakerJob {
    thread: WorkerSlot<ThreadHandle>,
    gate: Option<DevfileMountGuard<'static>>,
    delivery: Delivery,
}

impl SpeakerJob {
    pub(super) fn start(
        active: Mounted,
        target: ControllerId,
        volume: u8,
        gate: DevfileMountGuard<'static>,
    ) -> Result<Self, Mounted> {
        if STATE
            .compare_exchange(IDLE, RUNNING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(active);
        }
        CANCEL.store(false, Ordering::Release);
        // SAFETY: the successful state transition reserves INPUT and STACK.
        unsafe { addr_of_mut!(INPUT).write(MaybeUninit::new(Request { active, volume })) };
        let mut raw = ogc_lwp::sys::LWP_THREAD_NULL;
        match unsafe {
            ThreadHandle::create(
                &mut raw,
                Some(worker),
                null_mut(),
                addr_of_mut!(STACK.0).cast(),
                STACK_SIZE as u32,
                62,
            )
        } {
            Ok(thread) => Ok(Self {
                thread: WorkerSlot::new(Some(thread)),
                gate: Some(gate),
                delivery: Delivery::new(target),
            }),
            Err(_) => {
                // No worker started. Restore the same adapter and release gate.
                let Request { active, .. } = unsafe { addr_of_mut!(INPUT).read().assume_init() };
                STATE.store(IDLE, Ordering::Release);
                Err(active)
            }
        }
    }

    pub(super) fn cancel(&mut self) {
        self.delivery.cancel();
        CANCEL.store(true, Ordering::Release);
    }

    pub(super) fn failure(&self) -> Option<(&'static str, Option<i32>)> {
        self.thread.held("speaker WAV loader")
    }

    pub(super) fn poll(
        &mut self,
        selected: Option<ControllerId>,
    ) -> Option<Result<(Mounted, Option<Encoded>), &'static str>> {
        if !self.delivery.accepts(selected) {
            self.cancel();
        }
        if STATE.load(Ordering::Acquire) != READY {
            return None;
        }
        match self.thread.join_ready(|thread| thread.join().map(|_| ())) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(_) => return Some(Err("Could not join the speaker WAV worker")),
        }
        // SAFETY: the joined worker alone wrote OUTPUT and cannot access it now.
        let (active, result) = unsafe { addr_of_mut!(OUTPUT).read().assume_init() };
        STATE.store(IDLE, Ordering::Release);
        Some(Ok((
            active,
            self.delivery.accepts(selected).then_some(result),
        )))
    }
}

impl Drop for SpeakerJob {
    fn drop(&mut self) {
        if self.thread.pending() {
            // Never hand the filesystem to another caller after an unproved
            // join. This also covers dropping the app owner after a fatal error.
            self.cancel();
            if let Some(gate) = self.gate.take() {
                core::mem::forget(gate);
            }
        }
    }
}

pub(super) fn read_wav(
    mut active: Option<(Volume, &mut FatStorage)>,
    cancelled: impl FnMut() -> bool,
) -> Result<Vec<i16>, &'static str> {
    fn load(storage: &mut FatStorage, cancelled: &mut dyn FnMut() -> bool) -> Source<Vec<i16>> {
        if cancelled() {
            return Source::Missing;
        }
        match storage.file_size(PATH) {
            Ok(Some(size)) if size > MAX_BYTES as u64 => {
                return Source::Invalid("speaker.wav is too large");
            }
            Ok(None) => return Source::Missing,
            Err(_) => return Source::Invalid("Cannot read speaker.wav"),
            _ => {}
        }
        match storage.read_file(PATH, MAX_BYTES) {
            Ok(Some(bytes)) => match remote_speaker::resample::decode(&bytes, cancelled) {
                Ok(samples) => Source::Ready(samples),
                Err(error) => Source::Invalid(error),
            },
            Ok(None) => Source::Missing,
            Err(_) => Source::Invalid("Cannot read speaker.wav"),
        }
    }

    work::first_usable(cancelled, |volume, cancelled| {
        if let Some((selected, storage)) = active.as_mut()
            && *selected == volume
        {
            return load(storage, cancelled);
        }
        let was_mounted = FatStorage::is_mounted(volume);
        match FatStorage::mount(volume) {
            Ok(mut storage) => {
                let result = load(&mut storage, cancelled);
                if !was_mounted && storage.unmount().is_err() {
                    Source::CleanupFailed
                } else {
                    result
                }
            }
            Err(StorageError::Fat(ogc_fat::FatError::DeviceUnavailable)) => Source::Missing,
            Err(_) => Source::Invalid("Cannot mount speaker file volume"),
        }
    })
}

unsafe extern "C" fn worker(_: *mut c_void) -> *mut c_void {
    let mut request = unsafe { addr_of_mut!(INPUT).read().assume_init() };
    let raw = request
        .active
        .as_mut()
        .map(|(volume, storage)| (*volume, storage));
    let output = read_wav(raw, || CANCEL.load(Ordering::Acquire)).and_then(|mut samples| {
        if CANCEL.load(Ordering::Acquire) {
            return Err(remote_speaker::resample::CANCELLED);
        }
        for chunk in samples.chunks_mut(128) {
            if CANCEL.load(Ordering::Acquire) {
                return Err(remote_speaker::resample::CANCELLED);
            }
            remote_speaker::scale_samples(chunk, request.volume);
        }
        remote_speaker::encode_samples_cancellable(TestFormat::Adpcm, &samples, || {
            CANCEL.load(Ordering::Acquire)
        })
        .map_err(|_| "Out of memory")?
        .ok_or(remote_speaker::resample::CANCELLED)
    });
    unsafe { addr_of_mut!(OUTPUT).write(MaybeUninit::new((request.active, output))) };
    STATE.store(READY, Ordering::Release);
    null_mut()
}
