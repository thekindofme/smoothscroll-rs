#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGDirectDisplayID, CGError, CGEvent, CGGetDisplaysWithPoint};
use objc2_core_video::{kCVReturnSuccess, CVDisplayLink, CVOptionFlags, CVReturn, CVTimeStamp};

use crate::state;

const TIMER_PERIOD: Duration = Duration::from_nanos(8_333_333);
const DISPLAY_TIMEOUT: Duration = Duration::from_millis(100);
const PID_MASK: u64 = u32::MAX as u64;
const NEXT_GENERATION: u64 = PID_MASK + 1;

static WORKER: OnceLock<Thread> = OnceLock::new();
// Writers hold the animation lock. The low bits hold the PID (zero while idle).
// The generation distinguishes a stop/restart on the same PID even if both
// happen before the worker wakes up.
static REQUEST: AtomicU64 = AtomicU64::new(0);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static REFRESHES: AtomicU64 = AtomicU64::new(0);

pub fn init() -> std::io::Result<()> {
    if WORKER.get().is_none() {
        let worker = thread::Builder::new()
            .name("smoothscroll-clock".into())
            .spawn(run)?;
        let _ = WORKER.set(worker.thread().clone());
    }
    Ok(())
}

fn elapsed_ms() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn stalled() -> bool {
    elapsed_ms().saturating_sub(LAST_TICK_MS.load(Ordering::Relaxed)) > 250
}

pub fn ensure_running(target_pid: i32) {
    let previous = REQUEST.load(Ordering::Relaxed);
    if previous & PID_MASK == 0 {
        let request = previous.wrapping_add(NEXT_GENERATION) | u64::from(target_pid as u32);
        LAST_TICK_MS.store(elapsed_ms(), Ordering::Relaxed);
        REQUEST.store(request, Ordering::Release);
        wake_worker();
    }
}

pub fn target_pid() -> i32 {
    REQUEST.load(Ordering::Relaxed) as i32
}

pub fn stop() {
    if REQUEST.fetch_and(!PID_MASK, Ordering::Release) & PID_MASK != 0 {
        wake_worker();
    }
}

fn wake_worker() {
    if let Some(worker) = WORKER.get() {
        worker.unpark();
    }
}

fn current(request: u64) -> bool {
    REQUEST.load(Ordering::Acquire) == request
}

fn run() {
    crate::set_interactive_qos();
    let mut display_link = None;
    loop {
        let request = REQUEST.load(Ordering::Acquire);
        if request & PID_MASK == 0 {
            thread::park();
            continue;
        }

        if let Some(display) = display_under_cursor() {
            if display_link.as_ref().map(|(id, _)| *id) != Some(display) {
                display_link = new_display_link(display).map(|link| (display, link));
            }
            if let Some((_, link)) = &display_link {
                if run_display_link(request, link) {
                    continue;
                }
                // A display can disappear or stop delivering refresh callbacks.
                display_link = None;
            }
        }
        run_timer(request);
    }
}

fn display_under_cursor() -> Option<CGDirectDisplayID> {
    let event = CGEvent::new(None)?;
    let point = CGEvent::location(Some(&event));
    let mut display = 0;
    let mut count = 0;
    // SAFETY: Both output pointers are valid, and there is room for one display.
    let result = unsafe { CGGetDisplaysWithPoint(point, 1, &mut display, &mut count) };
    (result == CGError::Success && count != 0).then_some(display)
}

#[expect(
    deprecated,
    reason = "CVDisplayLink supports a worker thread on macOS 13"
)]
fn new_display_link(display: CGDirectDisplayID) -> Option<CFRetained<CVDisplayLink>> {
    let mut link = ptr::null_mut();
    // SAFETY: The out pointer is writable and points to storage for one link.
    let result =
        unsafe { CVDisplayLink::create_with_cg_display(display, NonNull::from(&mut link)) };
    if result != kCVReturnSuccess {
        return None;
    }
    // SAFETY: On success, Core Video returns a retained display link.
    let link = unsafe { CFRetained::from_raw(NonNull::new(link)?) };
    // SAFETY: The callback matches the Core Video ABI and uses only static state.
    let result = unsafe { link.set_output_callback(Some(display_refresh), ptr::null_mut()) };
    (result == kCVReturnSuccess).then_some(link)
}

extern "C-unwind" fn display_refresh(
    _: NonNull<CVDisplayLink>,
    _: NonNull<CVTimeStamp>,
    _: NonNull<CVTimeStamp>,
    _: CVOptionFlags,
    _: NonNull<CVOptionFlags>,
    _: *mut c_void,
) -> CVReturn {
    REFRESHES.fetch_add(1, Ordering::Relaxed);
    wake_worker();
    kCVReturnSuccess
}

/// Return false if the link could not start or stalled while the request was active.
#[expect(
    deprecated,
    reason = "CVDisplayLink supports a worker thread on macOS 13"
)]
fn run_display_link(request: u64, link: &CVDisplayLink) -> bool {
    let mut last_tick = None;
    let nominal = link.nominal_output_video_refresh_period();
    let first_interval = if nominal.timeValue > 0 && nominal.timeScale > 0 {
        nominal.timeValue as f64 / f64::from(nominal.timeScale)
    } else {
        1.0 / 60.0
    };
    let mut refresh = REFRESHES.load(Ordering::Relaxed);
    if !current(request) {
        return true;
    }
    if link.start() != kCVReturnSuccess {
        return false;
    }

    let started = Instant::now();
    while current(request) {
        let latest = REFRESHES.load(Ordering::Relaxed);
        if latest != refresh {
            let now = Instant::now();
            let interval = last_tick.replace(now).map_or(first_interval, |last| {
                now.duration_since(last).as_secs_f64()
            });
            tick(request, interval);
            refresh = latest;
        } else {
            let wait = DISPLAY_TIMEOUT.saturating_sub(last_tick.unwrap_or(started).elapsed());
            if wait.is_zero() {
                break;
            }
            thread::park_timeout(wait);
        }
    }
    link.stop();
    !current(request)
}

fn run_timer(request: u64) {
    let started = Instant::now();
    let mut previous = started;
    let mut deadline = started + TIMER_PERIOD;
    while current(request) {
        let now = Instant::now();
        if now < deadline {
            thread::park_timeout(deadline - now);
            continue;
        }

        tick(request, now.duration_since(previous).as_secs_f64());
        previous = now;
        deadline += TIMER_PERIOD;
        if deadline <= now {
            deadline = now + TIMER_PERIOD;
        }
    }
}

fn tick(request: u64, interval: f64) {
    autoreleasepool(|_| {
        let shared = state::shared();
        let (frame, template) = {
            let mut animation = state::lock(&shared.animation);
            if !current(request) {
                return;
            }
            LAST_TICK_MS.store(elapsed_ms(), Ordering::Relaxed);
            let modifiers = state::lock(&shared.input).modifiers;
            let frame = animation.engine.on_frame(interval, modifiers);
            let template = if frame.finished {
                animation.template.take()
            } else if frame.has_motion() {
                animation.template.clone()
            } else {
                None
            };
            (frame, template)
        };

        // Quartz posting stays outside the lock so the input tap can run independently.
        if let Some(template) = template.filter(|_| frame.has_motion() && current(request)) {
            template.post(frame.y, frame.x);
        }
        if frame.finished {
            let animation = state::lock(&shared.animation);
            // A new wheel event may have restarted the engine while we posted.
            if current(request) && !animation.engine.is_active() {
                stop();
            }
        }
    });
}
