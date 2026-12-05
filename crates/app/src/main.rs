mod clock;
mod config;
mod login;
mod poster;
mod state;
mod tap;
mod ui;

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer,
};

define_class!(
    // SAFETY: NSObject has no subclass restrictions, and AppKit calls
    // application delegate methods on the main thread.
    #[unsafe(super(NSObject))]
    #[name = "SmoothscrollApplicationDelegate"]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    // SAFETY: NSObject supplies the NSObjectProtocol implementation.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The selectors and signatures match NSApplicationDelegate.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _: &NSNotification) {
            let mtm = self.mtm();
            ui::status::sync(mtm);
            let installed = refresh_taps(mtm, true);
            schedule_timer(
                2.0,
                true,
                |mtm, _| {
                    refresh_taps(mtm, false);
                },
                mtm,
            );
            if !installed || ui::config().hide_status_icon {
                ui::settings::show(mtm);
            }
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn application_should_handle_reopen(&self, _: &NSApplication, _: bool) -> bool {
            ui::enable_if_hidden(self.mtm());
            ui::settings::show(self.mtm());
            false
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _: &NSNotification) {
            ui::config().save();
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject is the superclass and our Rust ivars are initialized.
        unsafe { msg_send![super(this), init] }
    }
}

fn main() {
    let mtm = MainThreadMarker::new().expect("AppKit must start on the main thread");
    autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        ui::load_config(mtm);
        ui::status::install_app_menu(&app, mtm);
        let delegate = Delegate::new(mtm);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        app.run();
        app.setDelegate(None);
    });
}

pub(crate) fn schedule_timer(
    seconds: f64,
    repeats: bool,
    action: fn(MainThreadMarker, &NSTimer),
    mtm: MainThreadMarker,
) {
    let block = RcBlock::new(move |timer: NonNull<NSTimer>| {
        // SAFETY: NSTimer supplies a live timer on the main run loop.
        action(mtm, unsafe { timer.as_ref() });
    });
    // SAFETY: The timer and its block are confined to the main run loop.
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(seconds, repeats, &block);
        if repeats {
            timer.setTolerance(seconds * 0.2);
        }
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
}

fn refresh_taps(mtm: MainThreadMarker, prompt: bool) -> bool {
    let installed = tap::refresh(mtm, prompt);
    ui::settings::set_permission_required(!installed);
    installed
}

fn set_interactive_qos() {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    // SAFETY: The class and relative priority are valid for the calling thread.
    unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
}
