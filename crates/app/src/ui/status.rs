//! Status item and application menu.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{ns_string, NSObject, NSObjectProtocol, NSString};

use super::{checkmark, config, settings, update_config};

thread_local! {
    static STATUS: RefCell<Option<StatusItem>> = const { RefCell::new(None) };
}

struct StatusItem {
    item: Retained<NSStatusItem>,
    enabled: Retained<NSMenuItem>,
    _target: Retained<MenuTarget>,
}

define_class!(
    // SAFETY: NSObject has no subclass restrictions, and these menu actions
    // run on the main thread.
    #[unsafe(super(NSObject))]
    #[name = "SmoothscrollMenuTarget"]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;

    // SAFETY: NSObject supplies the NSObjectProtocol implementation.
    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _: &NSMenuItem) {
            settings::show(self.mtm());
        }

        #[unsafe(method(toggleEnabled:))]
        fn toggle_enabled(&self, _: &NSMenuItem) {
            let mtm = self.mtm();
            update_config(mtm, |config| config.enabled = !config.enabled);
            sync(mtm);
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject is the superclass and our Rust ivars are initialized.
        unsafe { msg_send![super(this), init] }
    }
}

pub fn sync(mtm: MainThreadMarker) {
    let config = config();
    STATUS.with_borrow_mut(|status| {
        if config.hide_status_icon {
            if let Some(status) = status.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&status.item);
            }
        } else {
            let status = status.get_or_insert_with(|| StatusItem::new(mtm));
            status.enabled.setState(checkmark(config.enabled));
            if let Some(button) = status.item.button(mtm) {
                button.setAppearsDisabled(!config.enabled);
            }
        }
    });
}

/// Give the settings window the standard Quit shortcut even with the icon hidden.
pub fn install_app_menu(app: &NSApplication, mtm: MainThreadMarker) {
    let menu = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    let root = NSMenuItem::new(mtm);
    menu.addItem(&root);
    menu.setSubmenu_forItem(Some(&app_menu), &root);
    app_menu.addItem(&quit_item(app, mtm));
    app.setMainMenu(Some(&menu));
}

impl StatusItem {
    fn new(mtm: MainThreadMarker) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let image = [
                ns_string!("capsule.portrait.tophalf.filled"),
                ns_string!("computermouse"),
            ]
            .into_iter()
            .find_map(|name| {
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    name,
                    Some(ns_string!("smoothscroll")),
                )
            });
            if let Some(image) = image {
                image.setTemplate(true);
                button.setImage(Some(&image));
            } else {
                button.setTitle(ns_string!("Scroll"));
            }
            button.setToolTip(Some(ns_string!("smoothscroll")));
        }

        let target = MenuTarget::new(mtm);
        let menu = NSMenu::new(mtm);
        let enabled = menu_item(
            ns_string!("Enabled"),
            sel!(toggleEnabled:),
            &target,
            ns_string!(""),
            mtm,
        );
        menu.addItem(&enabled);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&menu_item(
            ns_string!("Settings…"),
            sel!(openSettings:),
            &target,
            ns_string!(","),
            mtm,
        ));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&quit_item(&NSApplication::sharedApplication(mtm), mtm));
        item.setMenu(Some(&menu));

        Self {
            item,
            enabled,
            _target: target,
        }
    }
}

fn quit_item(app: &NSApplication, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    menu_item(
        ns_string!("Quit smoothscroll"),
        sel!(terminate:),
        app,
        ns_string!("q"),
        mtm,
    )
}

fn menu_item(
    title: &NSString,
    action: Sel,
    target: &AnyObject,
    key: &NSString,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    // SAFETY: Each action is a valid one-argument selector on its target.
    // The status item owns its target, and NSApplication lives for the app lifetime.
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            title,
            Some(action),
            key,
        );
        item.setTarget(Some(target));
        item
    }
}
