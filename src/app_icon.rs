//! The application icon. There is one: Donchu's envelope in green on a dark
//! #2D353B tile, installed with the app. The window icon and the in-app logos
//! bind to the `AppIcon` Slint global, which is all X11 window managers need.
//! The other places that show it come from outside Slint's reach and need no
//! code:
//!
//! - the tray is a separate Slint compilation unit, whose picture
//!   src/tray.rs takes from the global's tray image;
//! - macOS draws the Dock and app switcher icon from the bundle;
//! - Linux launchers, and Wayland taskbars, look the icon up in the icon theme
//!   by the desktop entry's name;
//! - mobile home screens show the icon of the installed app.
//!
//! The global also names the platform, which Settings and onboarding word
//! their text by.

use crate::AppWindow;
use slint::ComponentHandle;

#[cfg(desktop)]
const PLATFORM: &str = crate::window_chrome::PLATFORM;
#[cfg(mobile)]
const PLATFORM: &str = crate::platform::NAME;

/// Name the platform to the windows' text. Call it before the window is first
/// shown.
pub(crate) fn describe_platform(app: &AppWindow) {
    app.global::<crate::AppIcon>().set_platform(PLATFORM.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::rc::Rc;

    struct Headless(Rc<MinimalSoftwareWindow>);
    impl slint::platform::Platform for Headless {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn the_one_icon_has_the_sizes_the_windows_and_the_tray_expect() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window))).unwrap();
        let app = AppWindow::new().unwrap();
        let icon = app.global::<crate::AppIcon>();
        let size = |image: slint::Image| (image.size().width, image.size().height);
        assert_eq!(size(icon.get_window_image()), (256, 256));
        assert_eq!(size(icon.get_tray_image()), (36, 36));
        assert_ne!(size(icon.get_logo()), (0, 0));

        describe_platform(&app);
        assert_eq!(icon.get_platform(), PLATFORM);
    }
}
