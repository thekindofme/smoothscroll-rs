#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::mpsc;
use std::thread;

use block2::RcBlock;
use engine::hotkeys::{modifier_family, FlagState};
use engine::{Modifiers, WheelAction, WheelInput};
use objc2::{rc::autoreleasepool, MainThreadMarker};
use objc2_application_services::{
    kAXTrustedCheckOptionPrompt, AXIsProcessTrusted, AXIsProcessTrustedWithOptions,
};
use objc2_core_foundation::{
    kCFRunLoopDefaultMode, CFBoolean, CFDictionary, CFMachPort, CFRetained, CFRunLoop,
    CFRunLoopSource,
};
use objc2_core_graphics::{
    CGEvent, CGEventField as Field, CGEventFlags, CGEventMask, CGEventTapCallBack,
    CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType as EventType,
};

use crate::{
    clock,
    poster::{Template, SYNTHETIC_MARKER},
    state,
};

fn is_trusted(prompt: bool) -> bool {
    // SAFETY: The constant is the framework's AX prompt key and the dictionary
    // contains the expected CFBoolean. Both trust queries are safe on the main thread.
    unsafe {
        if prompt {
            let options =
                CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true)]);
            AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
        } else {
            AXIsProcessTrusted()
        }
    }
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

struct Session {
    taps: Installed,
    thread: thread::JoinHandle<()>,
}

struct Installed {
    ports: [CFRetained<CFMachPort>; 2],
    run_loop: CFRetained<CFRunLoop>,
}

// SAFETY: The main thread receives retained handles. Quartz permits controlling taps
// from another thread, and CFRunLoopStop can wake the owning thread.
unsafe impl Send for Installed {}

pub fn refresh(mtm: MainThreadMarker, prompt: bool) -> bool {
    if !is_trusted(prompt) {
        stop(mtm);
        return false;
    }
    SESSION.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(Session::check_ports) {
            return true;
        }
        if let Some(session) = slot.take() {
            session.stop();
        }
        *slot = start();
        slot.as_ref().is_some_and(Session::check_ports)
    })
}

pub fn stop(_: MainThreadMarker) {
    SESSION.with_borrow_mut(|slot| {
        if let Some(session) = slot.take() {
            session.stop();
        }
    });
}

impl Session {
    fn check_ports(&self) -> bool {
        !self.thread.is_finished()
            && self.taps.ports.iter().all(|port| {
                if !port.is_valid() {
                    return false;
                }
                if CGEvent::tap_is_enabled(port) {
                    return true;
                }
                CGEvent::tap_enable(port, true);
                CGEvent::tap_is_enabled(port)
            })
    }

    fn stop(self) {
        for port in &self.taps.ports {
            CGEvent::tap_enable(port, false);
            port.invalidate();
        }
        self.taps.run_loop.stop();
        let _ = self.thread.join();
    }
}

fn start() -> Option<Session> {
    clock::init().ok()?;
    let (ready, installed) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("smoothscroll-taps".into())
        .spawn(move || run_taps(ready))
        .ok()?;
    Some(Session {
        taps: installed.recv().ok()?,
        thread,
    })
}

fn run_taps(ready: mpsc::SyncSender<Installed>) {
    crate::set_interactive_qos();
    let scroll_context = Cell::new(None);
    let input_context = Cell::new(None);
    let Some((run_loop, scroll, input)) = install_taps(&scroll_context, &input_context) else {
        return;
    };
    // SAFETY: This is the framework's default mode, used by CFRunLoop::run.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&scroll.source), mode);
    run_loop.add_source(Some(&input.source), mode);
    let ports = [scroll.port.clone(), input.port.clone()];
    let announce = RcBlock::new(move || {
        if let Some(run_loop) = CFRunLoop::current() {
            let _ = ready.send(Installed {
                ports: ports.clone(),
                run_loop,
            });
        }
    });
    // CFRunLoopStop only affects a running loop. Publish the handles on its first turn.
    // SAFETY: The block owns its captures and runs in the same mode as the tap sources.
    unsafe { run_loop.perform_block(mode.map(AsRef::as_ref), Some(&announce)) };
    CFRunLoop::run();
    stop_animation();
    state::lock(&state::shared().input).modifiers = Modifiers::default();
}

const fn event_mask(kind: EventType) -> CGEventMask {
    1 << kind.0
}

type TapContext = Cell<Option<NonNull<CFMachPort>>>;

struct Tap<'a> {
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    context: &'a TapContext,
}

impl Tap<'_> {
    fn new(
        context: &TapContext,
        options: CGEventTapOptions,
        mask: CGEventMask,
        callback: CGEventTapCallBack,
    ) -> Option<Tap<'_>> {
        // SAFETY: The callback is a Quartz tap callback. The context lives on the
        // run-loop thread and remains borrowed until the tap is invalidated.
        let port = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::AnnotatedSessionEventTap,
                CGEventTapPlacement::TailAppendEventTap,
                options,
                mask,
                callback,
                ptr::from_ref(context).cast_mut().cast(),
            )
        }?;
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&port), 0) else {
            port.invalidate();
            return None;
        };
        context.set(Some(CFRetained::as_ptr(&port)));
        Some(Tap {
            port,
            source,
            context,
        })
    }
}

impl Drop for Tap<'_> {
    fn drop(&mut self) {
        self.source.invalidate();
        self.port.invalidate();
        self.context.set(None);
    }
}

fn install_taps<'a>(
    scroll_context: &'a TapContext,
    input_context: &'a TapContext,
) -> Option<(CFRetained<CFRunLoop>, Tap<'a>, Tap<'a>)> {
    let run_loop = CFRunLoop::current()?;
    let bindings = state::lock(&state::shared().input).bindings;
    let mut mask = event_mask(EventType::FlagsChanged) | event_mask(EventType::LeftMouseDown);
    if bindings
        .into_iter()
        .flatten()
        .any(|key| modifier_family(key).is_none())
    {
        mask |= event_mask(EventType::KeyDown) | event_mask(EventType::KeyUp);
    }
    let input = Tap::new(
        input_context,
        CGEventTapOptions::ListenOnly,
        mask,
        Some(input_callback),
    )?;
    let scroll = Tap::new(
        scroll_context,
        CGEventTapOptions::Default,
        event_mask(EventType::ScrollWheel),
        Some(scroll_callback),
    )?;
    Some((run_loop, scroll, input))
}

extern "C-unwind" fn scroll_callback(
    _: CGEventTapProxy,
    kind: EventType,
    event: NonNull<CGEvent>,
    context: *mut c_void,
) -> *mut CGEvent {
    autoreleasepool(|_| match kind {
        EventType::TapDisabledByTimeout | EventType::TapDisabledByUserInput => {
            stop_animation();
            reenable(context);
            ptr::null_mut()
        }
        // SAFETY: Quartz lends the scroll event to this callback.
        EventType::ScrollWheel if handle_scroll(unsafe { event.as_ref() }) => ptr::null_mut(),
        _ => event.as_ptr(),
    })
}

extern "C-unwind" fn input_callback(
    _: CGEventTapProxy,
    kind: EventType,
    event: NonNull<CGEvent>,
    context: *mut c_void,
) -> *mut CGEvent {
    autoreleasepool(|_| {
        match kind {
            EventType::TapDisabledByTimeout | EventType::TapDisabledByUserInput => {
                stop_animation();
                state::lock(&state::shared().input).modifiers = Modifiers::default();
                reenable(context);
                return ptr::null_mut();
            }
            EventType::LeftMouseDown => stop_animation(),
            EventType::KeyDown | EventType::KeyUp | EventType::FlagsChanged => {
                // SAFETY: Quartz lends the keyboard event to this callback.
                handle_key(kind, unsafe { event.as_ref() });
            }
            _ => {}
        }
        event.as_ptr()
    })
}

fn reenable(context: *mut c_void) {
    // SAFETY: The callbacks receive their live TapContext on the tap thread.
    let Some(port) = (unsafe { context.cast::<TapContext>().as_ref() }).and_then(Cell::get) else {
        return;
    };
    // SAFETY: Tap owns the port until its run-loop source is invalidated.
    CGEvent::tap_enable(unsafe { port.as_ref() }, true);
}

fn stop_animation() {
    state::lock(&state::shared().animation).stop();
}

fn event_flags(event: &CGEvent) -> FlagState {
    let flags = CGEvent::flags(Some(event));
    FlagState {
        shift: flags.contains(CGEventFlags::MaskShift),
        control: flags.contains(CGEventFlags::MaskControl),
        option: flags.contains(CGEventFlags::MaskAlternate),
        command: flags.contains(CGEventFlags::MaskCommand),
        function: flags.contains(CGEventFlags::MaskSecondaryFn),
    }
}

fn handle_key(kind: EventType, event: &CGEvent) {
    let mut input = state::lock(&state::shared().input);
    if !input.enabled {
        return;
    }
    let bindings = input.bindings;
    if kind == EventType::FlagsChanged {
        input.modifiers.update_flags(bindings, event_flags(event));
    } else if let Ok(key) = u16::try_from(CGEvent::integer_value_field(
        Some(event),
        Field::KeyboardEventKeycode,
    )) {
        input
            .modifiers
            .update_key(bindings, key, kind == EventType::KeyDown);
    }
}

fn handle_scroll(event: &CGEvent) -> bool {
    let live_event = Some(event);
    if CGEvent::integer_value_field(live_event, Field::EventSourceUserData) == SYNTHETIC_MARKER
        || CGEvent::integer_value_field(live_event, Field::ScrollWheelEventScrollPhase) != 0
        || CGEvent::integer_value_field(live_event, Field::ScrollWheelEventMomentumPhase) != 0
        || CGEvent::integer_value_field(live_event, Field::ScrollWheelEventScrollCount) != 0
        || CGEvent::integer_value_field(live_event, Field::ScrollWheelEventIsContinuous) != 0
    {
        return false;
    }

    let input = WheelInput {
        y: VERTICAL.usable(event),
        x: HORIZONTAL.usable(event),
    };
    let shared = state::shared();
    let mut animation = state::lock(&shared.animation);
    let (settings, modifiers) = {
        let mut runtime = state::lock(&shared.input);
        if !runtime.enabled {
            return false;
        }
        let bindings = runtime.bindings;
        runtime.modifiers.update_flags(bindings, event_flags(event));
        (runtime.settings, runtime.modifiers)
    };
    if animation.engine.is_active() && clock::stalled() {
        animation.stop();
        return pass_through(event, settings.reverse);
    }
    let distance = match settings.on_wheel(input, modifiers) {
        WheelAction::PassThrough { reverse } => return pass_through(event, reverse),
        WheelAction::Smooth(distance) => distance,
    };
    let pid = CGEvent::integer_value_field(live_event, Field::EventTargetUnixProcessID);
    let Some(template) = i32::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .and_then(|pid| Template::capture(event, pid))
    else {
        return pass_through(event, settings.reverse);
    };
    let pid = template.pid;
    let previous = clock::target_pid();
    if previous != 0 && previous != pid {
        animation.stop();
    }
    animation.engine.scroll(distance, settings.duration);
    animation.template = Some(template);
    clock::ensure_running(pid);
    true
}

fn pass_through(event: &CGEvent, reverse: bool) -> bool {
    if reverse {
        VERTICAL.reverse(event);
        HORIZONTAL.reverse(event);
    }
    false
}

struct AxisFields {
    delta: Field,
    fixed: Field,
    point: Field,
}

const VERTICAL: AxisFields = AxisFields {
    delta: Field::ScrollWheelEventDeltaAxis1,
    fixed: Field::ScrollWheelEventFixedPtDeltaAxis1,
    point: Field::ScrollWheelEventPointDeltaAxis1,
};
const HORIZONTAL: AxisFields = AxisFields {
    delta: Field::ScrollWheelEventDeltaAxis2,
    fixed: Field::ScrollWheelEventFixedPtDeltaAxis2,
    point: Field::ScrollWheelEventPointDeltaAxis2,
};

impl AxisFields {
    fn usable(&self, event: &CGEvent) -> f64 {
        let point = CGEvent::integer_value_field(Some(event), self.point);
        if point != 0 {
            return point as f64;
        }
        let fixed = CGEvent::double_value_field(Some(event), self.fixed);
        if fixed != 0.0 {
            return fixed;
        }
        CGEvent::integer_value_field(Some(event), self.delta) as f64
    }

    fn reverse(&self, event: &CGEvent) {
        let delta = CGEvent::integer_value_field(Some(event), self.delta);
        let fixed = CGEvent::double_value_field(Some(event), self.fixed);
        let point = CGEvent::integer_value_field(Some(event), self.point);
        CGEvent::set_integer_value_field(Some(event), self.delta, delta.saturating_neg());
        CGEvent::set_double_value_field(Some(event), self.fixed, -fixed);
        CGEvent::set_integer_value_field(Some(event), self.point, point.saturating_neg());
    }
}
