//! The lazily constructed AppKit settings window.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::{self, NonNull};

use block2::RcBlock;
use engine::hotkeys::{key_label, modifier_family, ModifierFamily};
use engine::Settings;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor,
    NSControl, NSControlSize, NSControlStateValueOn, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSFont, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSImage,
    NSLayoutAttribute, NSLayoutConstraintOrientation, NSSlider, NSStackView,
    NSStackViewDistribution, NSStepper, NSSwitch, NSTextAlignment, NSTextField, NSTitlePosition,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_foundation::{
    ns_string, NSNotification, NSNumberFormatter, NSNumberFormatterStyle, NSObject,
    NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_service_management::SMAppServiceStatus;

use crate::{config::Config, login, schedule_timer};

use super::{checkmark, config, status, update_config};

const WIDTH: f64 = 440.0;
const INSET: f64 = 24.0;
const FORM_WIDTH: f64 = WIDTH - 2.0 * INSET;

thread_local! {
    static SETTINGS: OnceCell<SettingsWindow> = const { OnceCell::new() };
    static PERMISSION_REQUIRED: Cell<bool> = const { Cell::new(false) };
}

struct SettingsWindow {
    window: Retained<NSWindow>,
    permission: Retained<NSBox>,
    login: Retained<NSSwitch>,
    login_message: Retained<NSTextField>,
    smooth: Retained<NSSwitch>,
    reverse: Retained<NSSwitch>,
    hotkeys: [HotkeyRow; 3],
    numbers: [NumericRow; 3],
    recording: RefCell<Option<Recording>>,
    _target: Retained<SettingsTarget>,
}

struct Recording {
    index: usize,
    monitor: Retained<AnyObject>,
    finished: bool,
}

define_class!(
    // SAFETY: NSObject has no subclass restrictions. AppKit calls window
    // delegate methods and control actions on the main thread.
    #[unsafe(super(NSObject))]
    #[name = "SmoothscrollSettingsTarget"]
    #[thread_kind = MainThreadOnly]
    struct SettingsTarget;

    // SAFETY: NSObject supplies the NSObjectProtocol implementation.
    unsafe impl NSObjectProtocol for SettingsTarget {}

    // SAFETY: The selectors and signatures match NSWindowDelegate.
    unsafe impl NSWindowDelegate for SettingsTarget {
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _: &NSNotification) {
            crate::refresh_taps(self.mtm(), false);
            with_settings(SettingsWindow::refresh_login);
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _: &NSNotification) {
            with_settings(SettingsWindow::cancel_recording);
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _: &NSNotification) {
            with_settings(SettingsWindow::cancel_recording);
        }
    }

    impl SettingsTarget {
        #[unsafe(method(openAccessibility:))]
        fn open_accessibility(&self, _: &NSButton) {
            if let Some(url) = NSURL::URLWithString(ns_string!(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            )) {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }

        #[unsafe(method(setLaunchOnLogin:))]
        fn set_launch_on_login(&self, sender: &NSSwitch) {
            let result = login::set_enabled(sender.state() == NSControlStateValueOn);
            with_settings(|settings| {
                settings.refresh_login();
                if let Err(error) = result {
                    settings.set_login_message(&format!("Couldn't change this. {error}"));
                }
            });
        }

        #[unsafe(method(setHideStatusIcon:))]
        fn set_hide_status_icon(&self, sender: &NSSwitch) {
            let mtm = self.mtm();
            update_config(mtm, |config| config.hide_status_icon = sender.state() == NSControlStateValueOn);
            status::sync(mtm);
        }

        #[unsafe(method(setSmooth:))]
        fn set_smooth(&self, sender: &NSSwitch) {
            update_config(self.mtm(), |config| config.smooth = sender.state() == NSControlStateValueOn);
        }

        #[unsafe(method(setReverse:))]
        fn set_reverse(&self, sender: &NSSwitch) {
            update_config(self.mtm(), |config| config.reverse = sender.state() == NSControlStateValueOn);
        }

        #[unsafe(method(recordHotkey:))]
        fn record_hotkey(&self, sender: &NSButton) {
            with_settings(|settings| settings.start_recording(sender.tag() as usize, self.mtm()));
        }

        #[unsafe(method(clearHotkey:))]
        fn clear_hotkey(&self, sender: &NSButton) {
            with_settings(|settings| {
                settings.cancel_recording();
                if let Some(row) = settings.hotkeys.get(sender.tag() as usize) {
                    update_config(self.mtm(), |config| *(row.binding)(config) = None);
                    row.refresh();
                }
            });
        }

        #[unsafe(method(changeNumber:))]
        fn change_number(&self, sender: &NSControl) {
            with_settings(|settings| {
                let tag = sender.tag() as usize;
                if let Some(row) = settings.numbers.get(tag % 10) {
                    row.change(sender.doubleValue(), tag < 10, self.mtm());
                }
            });
        }

        #[unsafe(method(resetScrolling:))]
        fn reset_scrolling(&self, _: &NSButton) {
            with_settings(|settings| {
                settings.cancel_recording();
                update_config(self.mtm(), Config::reset_scrolling);
                settings.refresh_scrolling();
            });
        }
    }
);

impl SettingsTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject is the superclass and our Rust ivars are initialized.
        unsafe { msg_send![super(this), init] }
    }
}

pub fn show(mtm: MainThreadMarker) {
    SETTINGS.with(|cell| {
        let settings = cell.get_or_init(|| SettingsWindow::new(mtm));
        settings.refresh_login();
        #[expect(deprecated, reason = "Accessory app activation on macOS 13")]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        settings.window.makeKeyAndOrderFront(None);
    });
}

pub fn set_permission_required(required: bool) {
    if PERMISSION_REQUIRED.replace(required) != required {
        with_settings(|settings| {
            settings.permission.setHidden(!required);
            settings.fit_to_content();
        });
    }
}

fn with_settings(action: impl FnOnce(&SettingsWindow)) {
    SETTINGS.with(|cell| {
        if let Some(settings) = cell.get() {
            action(settings);
        }
    });
}

impl SettingsWindow {
    fn new(mtm: MainThreadMarker) -> Self {
        // SAFETY: Creation is on the main thread. The content size and backing
        // store are valid, and a Retained window must not release itself on close.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::ZERO,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("smoothscroll"));
        window.setTitlebarAppearsTransparent(true);
        window.setAutorecalculatesKeyViewLoop(true);

        let target = SettingsTarget::new(mtm);
        window.setDelegate(Some(ProtocolObject::from_ref(&*target)));

        let content = NSView::new(mtm);
        set_width(&content, WIDTH);
        let form = stack(
            NSUserInterfaceLayoutOrientation::Vertical,
            NSLayoutAttribute::Leading,
            6.0,
            mtm,
        );
        form.setDetachesHiddenViews(true);
        form.setTranslatesAutoresizingMaskIntoConstraints(false);
        content.addSubview(&form);
        form.leadingAnchor()
            .constraintEqualToAnchor_constant(&content.leadingAnchor(), INSET)
            .setActive(true);
        form.trailingAnchor()
            .constraintEqualToAnchor_constant(&content.trailingAnchor(), -INSET)
            .setActive(true);
        form.topAnchor()
            .constraintEqualToAnchor_constant(&content.topAnchor(), 8.0)
            .setActive(true);
        form.bottomAnchor()
            .constraintEqualToAnchor_constant(&content.bottomAnchor(), -20.0)
            .setActive(true);

        let permission = callout(&target);
        form.addArrangedSubview(&permission);
        permission.setHidden(!PERMISSION_REQUIRED.get());

        section_title("General", &form, 20.0);
        let login_message = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        style_hint(&login_message);
        set_width(&login_message, FORM_WIDTH - 60.0);
        let login = switch(
            "Launch at login",
            Some(&login_message),
            sel!(setLaunchOnLogin:),
            &target,
            &form,
        );
        login_message.setHidden(true);

        let icon_message = NSTextField::labelWithString(
            ns_string!("Open smoothscroll again to get back here."),
            mtm,
        );
        style_hint(&icon_message);
        let hide_icon = switch(
            "Hide menu bar icon",
            Some(&icon_message),
            sel!(setHideStatusIcon:),
            &target,
            &form,
        );
        hide_icon.setState(checkmark(config().hide_status_icon));

        section_title("Scrolling", &form, 22.0);
        let smooth = switch("Smooth scrolling", None, sel!(setSmooth:), &target, &form);
        let reverse = switch("Reverse direction", None, sel!(setReverse:), &target, &form);
        reverse.setToolTip(Some(ns_string!(
            "Flips the mouse wheel. Trackpads are not affected."
        )));

        let numbers = [
            NumericSpec {
                title: "Step",
                tooltip: "The shortest distance one wheel notch scrolls.",
                range: Settings::STEP_RANGE,
                number: |c| &mut c.step,
                min_decimals: 0,
                suffix: " px",
                slider_snap: 1.0,
                stepper_increment: 1.0,
            },
            NumericSpec {
                title: "Speed",
                tooltip: "How far each notch travels. Higher is faster.",
                range: Settings::SPEED_RANGE,
                number: |c| &mut c.speed,
                min_decimals: 1,
                suffix: "×",
                slider_snap: 0.1,
                stepper_increment: 0.1,
            },
            NumericSpec {
                title: "Duration",
                tooltip: "How long the glide lasts. Higher is smoother.",
                range: Settings::DURATION_RANGE,
                number: |c| &mut c.duration,
                min_decimals: 1,
                suffix: "",
                slider_snap: 0.05,
                stepper_increment: 0.05,
            },
        ]
        .map(|spec| NumericRow::new(spec, &target, &form));
        for (index, row) in numbers.iter().enumerate() {
            row.slider.setTag(index as isize);
            row.field.setTag(10 + index as isize);
            row.stepper.setTag(20 + index as isize);
        }

        section_title("Hold to", &form, 22.0);
        let hotkeys = [
            ("Scroll 5× faster", (|c| &mut c.dash_key) as Binding),
            ("Scroll horizontally", |c| &mut c.toggle_key),
            ("Skip smoothing", |c| &mut c.block_key),
        ]
        .map(|(title, binding)| HotkeyRow::new(title, binding, &target, &form));
        for (index, row) in hotkeys.iter().enumerate() {
            row.key.setTag(index as isize);
            row.clear.setTag(index as isize);
        }

        let reset = button(
            ns_string!("Reset to defaults"),
            sel!(resetScrolling:),
            &target,
        );
        reset.setToolTip(Some(ns_string!(
            "Restores scrolling and keys. Login and menu bar options are kept."
        )));
        let footer = stack(
            NSUserInterfaceLayoutOrientation::Vertical,
            NSLayoutAttribute::Trailing,
            0.0,
            mtm,
        );
        set_width(&footer, FORM_WIDTH);
        footer.addArrangedSubview(&reset);
        add_after(&form, &footer, 20.0);
        window.setContentView(Some(&content));

        let settings = Self {
            window,
            permission,
            login,
            login_message,
            smooth,
            reverse,
            hotkeys,
            numbers,
            recording: RefCell::new(None),
            _target: target,
        };
        settings.refresh_scrolling();
        settings.fit_to_content();
        settings.window.center();
        settings
    }

    fn fit_to_content(&self) {
        let content = self.window.contentView().expect("settings content view");
        content.layoutSubtreeIfNeeded();
        let frame = self.window.frame();
        let mut new = self
            .window
            .frameRectForContentRect(NSRect::new(NSPoint::ZERO, content.fittingSize()));
        new.origin.x = frame.origin.x;
        new.origin.y = frame.max().y - new.size.height;
        self.window
            .setFrame_display_animate(new, true, self.window.isVisible());
    }

    fn refresh_login(&self) {
        let status = login::status();
        let enabled = login::is_enabled(status);
        self.login.setState(checkmark(enabled));
        self.set_login_message(if status == SMAppServiceStatus::RequiresApproval {
            "Allow smoothscroll in System Settings → General → Login Items."
        } else {
            ""
        });
    }

    fn set_login_message(&self, message: &str) {
        let text = NSString::from_str(message);
        if self.login_message.stringValue() != text {
            self.login_message.setStringValue(&text);
            self.login_message.setHidden(message.is_empty());
            self.fit_to_content();
        }
    }

    fn refresh_scrolling(&self) {
        let config = config();
        self.smooth.setState(checkmark(config.smooth));
        self.reverse.setState(checkmark(config.reverse));
        for row in &self.hotkeys {
            row.refresh();
        }
        for row in &self.numbers {
            row.refresh();
        }
    }

    fn start_recording(&self, index: usize, mtm: MainThreadMarker) {
        let was_recording = self
            .recording
            .borrow()
            .as_ref()
            .is_some_and(|r| r.index == index && !r.finished);
        self.cancel_recording();
        if was_recording {
            return;
        }
        let Some(row) = self.hotkeys.get(index) else {
            return;
        };

        let block = RcBlock::new(move |event| handle_key_event(event, mtm));
        // SAFETY: The local handler returns the original live event pointer or
        // null to consume it. AppKit copies the block and invokes it on the main thread.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::FlagsChanged,
                &block,
            )
        };
        if let Some(monitor) = monitor {
            self.recording.replace(Some(Recording {
                index,
                monitor,
                finished: false,
            }));
            row.key.setTitle(ns_string!("Press a key…"));
        }
    }

    fn cancel_recording(&self) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        // SAFETY: This is the token from addLocalMonitor and taking it
        // prevents a second removal. The settings window runs on the main thread.
        unsafe { NSEvent::removeMonitor(&recording.monitor) };
        if let Some(row) = self.hotkeys.get(recording.index) {
            row.refresh();
        }
    }

    fn finish_recording(&self, key: Option<u16>, mtm: MainThreadMarker) -> bool {
        let index = {
            let mut slot = self.recording.borrow_mut();
            let Some(recording) = slot.as_mut().filter(|r| !r.finished) else {
                return false;
            };
            recording.finished = true;
            recording.index
        };
        if let Some(row) = self.hotkeys.get(index) {
            if let Some(key) = key {
                update_config(mtm, |config| *(row.binding)(config) = Some(key));
            }
            row.refresh();
        }
        // Remove the monitor after its callback has returned to AppKit.
        schedule_timer(
            0.0,
            false,
            |_, _| {
                with_settings(|settings| {
                    if settings
                        .recording
                        .borrow()
                        .as_ref()
                        .is_some_and(|r| r.finished)
                    {
                        settings.cancel_recording();
                    }
                });
            },
            mtm,
        );
        true
    }
}

fn handle_key_event(event: NonNull<NSEvent>, mtm: MainThreadMarker) -> *mut NSEvent {
    // SAFETY: AppKit passes a live event for this local monitor callback.
    let key_event = unsafe { event.as_ref() };
    let key = key_event.keyCode();
    if key_event.r#type() == NSEventType::FlagsChanged {
        let mask = match modifier_family(key) {
            Some(ModifierFamily::Shift) => NSEventModifierFlags::Shift,
            Some(ModifierFamily::Control) => NSEventModifierFlags::Control,
            Some(ModifierFamily::Option) => NSEventModifierFlags::Option,
            Some(ModifierFamily::Command) => NSEventModifierFlags::Command,
            Some(ModifierFamily::Function) => NSEventModifierFlags::Function,
            None => return event.as_ptr(),
        };
        if !key_event.modifierFlags().contains(mask) {
            return event.as_ptr();
        }
    }
    const ESCAPE: u16 = 53;
    let mut consumed = false;
    with_settings(|settings| {
        consumed = settings.finish_recording((key != ESCAPE).then_some(key), mtm);
    });
    if consumed {
        ptr::null_mut()
    } else {
        event.as_ptr()
    }
}

type Binding = fn(&mut Config) -> &mut Option<u16>;

struct HotkeyRow {
    binding: Binding,
    key: Retained<NSButton>,
    clear: Retained<NSButton>,
}

impl HotkeyRow {
    fn new(title: &str, binding: Binding, target: &SettingsTarget, form: &NSStackView) -> Self {
        let mtm = target.mtm();
        let key = button(ns_string!(""), sel!(recordHotkey:), target);
        set_width(&key, 128.0);
        key.setToolTip(Some(ns_string!("Click, then press a key. Esc cancels.")));
        key.setAccessibilityLabel(Some(&NSString::from_str(&format!("{title} key"))));
        let clear_label = ns_string!("Clear key");
        let clear = if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("xmark.circle.fill"),
            Some(clear_label),
        ) {
            // SAFETY: SettingsWindow retains the target of clearHotkey: for the button's lifetime.
            unsafe {
                NSButton::buttonWithImage_target_action(
                    &image,
                    Some(target),
                    Some(sel!(clearHotkey:)),
                    mtm,
                )
            }
        } else {
            button(ns_string!("×"), sel!(clearHotkey:), target)
        };
        clear.setBordered(false);
        clear.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        clear.setToolTip(Some(clear_label));
        clear.setAccessibilityLabel(Some(clear_label));
        let controls = stack(
            NSUserInterfaceLayoutOrientation::Horizontal,
            NSLayoutAttribute::CenterY,
            6.0,
            mtm,
        );
        controls.setDetachesHiddenViews(true);
        controls.addArrangedSubview(&clear);
        controls.addArrangedSubview(&key);
        let title = NSTextField::labelWithString(&NSString::from_str(title), mtm);
        form.addArrangedSubview(&row(&title, None, &controls));
        Self {
            binding,
            key,
            clear,
        }
    }

    fn refresh(&self) {
        let key = *(self.binding)(&mut config());
        let label = key.map_or("Record key", key_label);
        self.key.setTitle(&NSString::from_str(label));
        self.clear.setHidden(key.is_none());
    }
}

struct NumericSpec {
    title: &'static str,
    tooltip: &'static str,
    range: (f64, f64),
    number: fn(&mut Config) -> &mut f64,
    min_decimals: usize,
    suffix: &'static str,
    slider_snap: f64,
    stepper_increment: f64,
}

struct NumericRow {
    slider: Retained<NSSlider>,
    field: Retained<NSTextField>,
    stepper: Retained<NSStepper>,
    spec: NumericSpec,
}

impl NumericRow {
    fn new(spec: NumericSpec, target: &SettingsTarget, form: &NSStackView) -> Self {
        let mtm = target.mtm();
        let (min, max) = spec.range;
        let action = sel!(changeNumber:);
        let field = NSTextField::new(mtm);
        let stepper = NSStepper::new(mtm);
        // SAFETY: All three controls send one NSControl argument to a selector
        // on their live settings target, which is retained by SettingsWindow.
        let slider = unsafe {
            field.setTarget(Some(target));
            field.setAction(Some(action));
            stepper.setTarget(Some(target));
            stepper.setAction(Some(action));
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                min,
                min,
                max,
                Some(target),
                Some(action),
                mtm,
            )
        };
        slider.setContinuous(true);
        slider.setContentHuggingPriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );

        let formatter = NSNumberFormatter::new();
        formatter.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
        formatter.setUsesGroupingSeparator(false);
        formatter.setMinimumFractionDigits(spec.min_decimals);
        formatter.setMaximumFractionDigits(2);
        formatter.setPositiveSuffix(Some(&NSString::from_str(spec.suffix)));
        formatter.setLenient(true);
        // SAFETY: AppKit exports this immutable font weight on all supported versions.
        field.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
            13.0,
            unsafe { NSFontWeightRegular },
        )));
        field.setEditable(true);
        field.setSelectable(true);
        field.setBezeled(true);
        field.setFormatter(Some(&formatter));
        field.setAlignment(NSTextAlignment::Center);
        if let Some(cell) = field.cell() {
            cell.setSendsActionOnEndEditing(true);
        }
        set_width(&field, 68.0);

        stepper.setMinValue(min);
        stepper.setMaxValue(max);
        stepper.setIncrement(spec.stepper_increment);
        stepper.setValueWraps(false);
        let name = NSString::from_str(spec.title);
        let title = NSTextField::labelWithString(&name, mtm);
        set_width(&title, 64.0);
        let tooltip = NSString::from_str(spec.tooltip);
        title.setToolTip(Some(&tooltip));
        slider.setToolTip(Some(&tooltip));
        slider.setAccessibilityLabel(Some(&name));
        field.setAccessibilityLabel(Some(&name));
        stepper.setAccessibilityLabel(Some(&name));

        let controls = stack(
            NSUserInterfaceLayoutOrientation::Horizontal,
            NSLayoutAttribute::CenterY,
            10.0,
            mtm,
        );
        controls.addArrangedSubview(&slider);
        controls.addArrangedSubview(&field);
        controls.addArrangedSubview(&stepper);
        controls.setCustomSpacing_afterView(6.0, &field);
        form.addArrangedSubview(&row(&title, None, &controls));
        Self {
            slider,
            field,
            stepper,
            spec,
        }
    }

    fn change(&self, value: f64, from_slider: bool, mtm: MainThreadMarker) {
        if value.is_finite() {
            let value = self.rounded(if from_slider {
                (value / self.spec.slider_snap).round() * self.spec.slider_snap
            } else {
                value
            });
            update_config(mtm, |config| *(self.spec.number)(config) = value);
        }
        self.refresh();
    }

    fn refresh(&self) {
        let value = self.rounded(*(self.spec.number)(&mut config()));
        self.slider.setDoubleValue(value);
        self.field.setDoubleValue(value);
        self.stepper.setDoubleValue(value);
    }

    fn rounded(&self, value: f64) -> f64 {
        (value.clamp(self.spec.range.0, self.spec.range.1) * 100.0).round() / 100.0
    }
}

fn stack(
    orientation: NSUserInterfaceLayoutOrientation,
    alignment: NSLayoutAttribute,
    spacing: f64,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::new(mtm);
    stack.setOrientation(orientation);
    stack.setDistribution(NSStackViewDistribution::Fill);
    stack.setAlignment(alignment);
    stack.setSpacing(spacing);
    stack
}

fn add_after(form: &NSStackView, view: &NSView, gap: f64) {
    if let Some(previous) = form.arrangedSubviews().lastObject() {
        form.setCustomSpacing_afterView(gap, &previous);
    }
    form.addArrangedSubview(view);
}

fn section_title(text: &str, form: &NSStackView, gap: f64) {
    let title = NSTextField::labelWithString(&NSString::from_str(text), form.mtm());
    // SAFETY: AppKit exports this immutable font weight on all supported versions.
    title.setFont(Some(&NSFont::systemFontOfSize_weight(11.0, unsafe {
        NSFontWeightMedium
    })));
    title.setTextColor(Some(&NSColor::secondaryLabelColor()));
    add_after(form, &title, gap);
    form.setCustomSpacing_afterView(8.0, &title);
}

fn row(
    title: &NSTextField,
    subtitle: Option<&NSTextField>,
    control: &NSView,
) -> Retained<NSStackView> {
    let mtm = control.mtm();
    let horizontal = NSLayoutConstraintOrientation::Horizontal;
    title.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    title.setTextColor(Some(&NSColor::labelColor()));
    title.setContentHuggingPriority_forOrientation(1.0, horizontal);
    let alignment = if subtitle.is_some() {
        NSLayoutAttribute::Top
    } else {
        NSLayoutAttribute::CenterY
    };
    let row = stack(
        NSUserInterfaceLayoutOrientation::Horizontal,
        alignment,
        10.0,
        mtm,
    );
    set_width(&row, FORM_WIDTH);
    row.heightAnchor()
        .constraintGreaterThanOrEqualToConstant(28.0)
        .setActive(true);
    if let Some(subtitle) = subtitle {
        let labels = stack(
            NSUserInterfaceLayoutOrientation::Vertical,
            NSLayoutAttribute::Leading,
            2.0,
            mtm,
        );
        labels.setHuggingPriority_forOrientation(1.0, horizontal);
        labels.setDetachesHiddenViews(true);
        labels.addArrangedSubview(title);
        labels.addArrangedSubview(subtitle);
        row.addArrangedSubview(&labels);
    } else {
        row.addArrangedSubview(title);
    }
    control.setContentHuggingPriority_forOrientation(750.0, horizontal);
    row.addArrangedSubview(control);
    row
}

fn callout(target: &SettingsTarget) -> Retained<NSBox> {
    let mtm = target.mtm();
    let permission = NSBox::new(mtm);
    permission.setBoxType(NSBoxType::Custom);
    permission.setTitlePosition(NSTitlePosition::NoTitle);
    permission.setContentViewMargins(NSSize::ZERO);
    permission.setCornerRadius(10.0);
    permission.setBorderWidth(1.0);
    permission.setBorderColor(&NSColor::separatorColor());
    permission.setFillColor(&NSColor::controlBackgroundColor());
    set_width(&permission, FORM_WIDTH);

    let title = NSTextField::labelWithString(ns_string!("Allow Accessibility access"), mtm);
    // SAFETY: AppKit exports this immutable font weight on all supported versions.
    title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        NSFontWeightSemibold
    })));
    title.setTextColor(Some(&NSColor::labelColor()));
    let body = NSTextField::wrappingLabelWithString(
        ns_string!("Turn on smoothscroll under Privacy & Security to start smoothing."),
        mtm,
    );
    style_hint(&body);
    body.setPreferredMaxLayoutWidth(215.0);
    let labels = stack(
        NSUserInterfaceLayoutOrientation::Vertical,
        NSLayoutAttribute::Leading,
        2.0,
        mtm,
    );
    labels.addArrangedSubview(&title);
    labels.addArrangedSubview(&body);

    let open = button(
        ns_string!("Open System Settings"),
        sel!(openAccessibility:),
        target,
    );
    open.setControlSize(NSControlSize::Small);
    open.setBezelColor(Some(&NSColor::controlAccentColor()));
    open.setContentHuggingPriority_forOrientation(750.0, NSLayoutConstraintOrientation::Horizontal);
    let contents = stack(
        NSUserInterfaceLayoutOrientation::Horizontal,
        NSLayoutAttribute::CenterY,
        12.0,
        mtm,
    );
    contents.addArrangedSubview(&labels);
    contents.addArrangedSubview(&open);
    contents.setTranslatesAutoresizingMaskIntoConstraints(false);
    permission.addSubview(&contents);
    for constraint in [
        contents
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&permission.leadingAnchor(), 14.0),
        contents
            .trailingAnchor()
            .constraintEqualToAnchor_constant(&permission.trailingAnchor(), -14.0),
        contents
            .topAnchor()
            .constraintEqualToAnchor_constant(&permission.topAnchor(), 12.0),
        contents
            .bottomAnchor()
            .constraintEqualToAnchor_constant(&permission.bottomAnchor(), -12.0),
    ] {
        constraint.setActive(true);
    }
    permission
}

fn style_hint(label: &NSTextField) {
    label.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
}

fn set_width(view: &NSView, width: f64) {
    view.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
}

fn switch(
    title: &str,
    subtitle: Option<&NSTextField>,
    action: Sel,
    target: &SettingsTarget,
    form: &NSStackView,
) -> Retained<NSSwitch> {
    let mtm = target.mtm();
    let name = NSString::from_str(title);
    let control = NSSwitch::new(mtm);
    control.setControlSize(NSControlSize::Small);
    control.setAccessibilityLabel(Some(&name));
    // SAFETY: Each selector takes an NSSwitch and SettingsWindow retains its target.
    unsafe {
        control.setTarget(Some(target));
        control.setAction(Some(action));
    }
    let title = NSTextField::labelWithString(&name, mtm);
    form.addArrangedSubview(&row(&title, subtitle, &control));
    control
}

fn button(label: &NSString, action: Sel, target: &SettingsTarget) -> Retained<NSButton> {
    // SAFETY: The selector is a declared button action on the retained target.
    unsafe {
        NSButton::buttonWithTitle_target_action(label, Some(target), Some(action), target.mtm())
    }
}
