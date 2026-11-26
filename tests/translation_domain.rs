//! Slint looks up bundled translations in `lang/<language>/LC_MESSAGES/<package>.po`,
//! so the catalogs must carry the package's name.

use rmail::{AppWindow, MailboxRole, MailboxWords};
use slint::ComponentHandle;
use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::rc::Rc;

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

#[test]
fn russian_translation_loads() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let app = AppWindow::new().unwrap();
    let words = app.global::<MailboxWords>();

    slint::select_bundled_translation("en").unwrap();
    assert_eq!(words.invoke_name(MailboxRole::Inbox), "Inbox");
    slint::select_bundled_translation("ru").unwrap();
    assert_eq!(words.invoke_name(MailboxRole::Inbox), "Входящие");
    slint::select_bundled_translation("en").unwrap();
}
