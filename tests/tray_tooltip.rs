//! The tray's tooltip says how many unread messages there are, or
//! conversations where the mail list shows those, under the app's name, and
//! only the name while there are none. The tray has no title, which macOS
//! would show as text beside the menu bar icon.

use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::rc::Rc;

slint::slint! {
    #[edition = "1.19"]
    import { RmailTray } from "../ui/tray.slint";

    export component TrayHarness inherits RmailTray {
        in property <int> count;
        in property <bool> grouped;
        out property <string> shown-tooltip: self.tooltip;
        out property <string> shown-title: self.title;
        // No picture, so no platform tray icon is made.
        image: @image-url("");
        unread: root.count;
        conversations: root.grouped;
    }
}

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

#[test]
fn the_tooltip_says_the_count_under_the_name() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let tray = TrayHarness::new().unwrap();
    assert_eq!(tray.get_shown_tooltip(), "rmail");
    tray.set_count(3);
    assert_eq!(tray.get_shown_tooltip(), "rmail\n3 unread messages");
    tray.set_count(1);
    assert_eq!(tray.get_shown_tooltip(), "rmail\n1 unread message");
    tray.set_count(0);
    assert_eq!(tray.get_shown_tooltip(), "rmail");
    // The count is of conversations where the mail list shows those.
    tray.set_grouped(true);
    tray.set_count(4);
    assert_eq!(tray.get_shown_tooltip(), "rmail\n4 unread conversations");
    tray.set_count(1);
    assert_eq!(tray.get_shown_tooltip(), "rmail\n1 unread conversation");
}

#[test]
fn title_is_empty() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let tray = TrayHarness::new().unwrap();
    assert_eq!(tray.get_shown_title(), "");
    // The tooltip keeps the name.
    assert_eq!(tray.get_shown_tooltip(), "rmail");
}
