//! The System theme follows the OS. Choosing it again after Dark or Light
//! must pick up the OS scheme, keep following OS changes, and windows opened
//! while it is chosen must match.

use i_slint_core::items::ColorScheme;
use i_slint_core::window::WindowInner;
use rmail::{AppTheme, AppWindow, ComposerWindow, MessageColors, ThemeUtilities};
use slint::Color;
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

/// What the platform backend reports when the OS appearance changes.
fn set_os_scheme(app: &AppWindow, scheme: ColorScheme) {
    WindowInner::from_pub(app.window())
        .context()
        .set_color_scheme(scheme);
}

/// Whether the main window is dark once its `changed` handlers ran, as they
/// do before every frame.
fn dark(app: &AppWindow) -> bool {
    slint::platform::update_timers_and_animations();
    let dark = app.global::<AppTheme>().get_dark();
    assert_eq!(
        app.global::<MessageColors>().get_dark(),
        dark,
        "message colors follow the theme"
    );
    dark
}

fn choose(app: &AppWindow, mode: &str) {
    app.set_theme_mode(mode.into());
}

#[test]
fn system_theme_follows_the_os_after_a_forced_one() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let app = AppWindow::new().unwrap();
    set_os_scheme(&app, ColorScheme::Dark);
    assert!(dark(&app), "System on a dark OS");

    for forced in ["dark", "light"] {
        choose(&app, forced);
        assert_eq!(dark(&app), forced == "dark", "{forced} is forced");
        choose(&app, "system");
        assert!(dark(&app), "System after {forced} on a dark OS");
    }

    set_os_scheme(&app, ColorScheme::Light);
    assert!(!dark(&app), "System follows the OS turning light");
    choose(&app, "dark");
    assert!(dark(&app), "Dark on a light OS");
    choose(&app, "system");
    assert!(!dark(&app), "System after Dark on a light OS");
    set_os_scheme(&app, ColorScheme::Dark);
    assert!(dark(&app), "System follows the OS turning dark");

    let composer = ComposerWindow::new().unwrap();
    slint::platform::update_timers_and_animations();
    assert!(
        composer.global::<AppTheme>().get_dark(),
        "a composer window opened on System matches a dark OS"
    );
    set_os_scheme(&app, ColorScheme::Light);
    slint::platform::update_timers_and_animations();
    assert!(
        !composer.global::<AppTheme>().get_dark(),
        "the composer window follows the OS too"
    );
}

/// WCAG relative luminance of an sRGB color.
fn luminance(color: Color) -> f64 {
    let linear = |channel: u8| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red()) + 0.7152 * linear(color.green()) + 0.0722 * linear(color.blue())
}

/// WCAG contrast ratio between two opaque colors.
fn contrast(first: Color, second: Color) -> f64 {
    let (a, b) = (luminance(first), luminance(second));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn rgb(color: Color) -> (u8, u8, u8) {
    (color.red(), color.green(), color.blue())
}

/// A fresh window uses the Everforest palette, and its text stays readable on
/// every surface and on the primary button in both schemes.
#[test]
fn everforest_is_the_default_preset() {
    slint::platform::set_platform(Box::new(Headless)).ok();
    let app = AppWindow::new().unwrap();
    let theme = app.global::<AppTheme>();
    assert_eq!(theme.get_preset(), "everforest");

    for (mode, surface, page, text, primary) in [
        (
            "dark",
            (0x2d, 0x35, 0x3b),
            (0x23, 0x2a, 0x2e),
            (0xd3, 0xc6, 0xaa),
            (0xa7, 0xc0, 0x80),
        ),
        (
            "light",
            (0xfd, 0xf6, 0xe3),
            (0xef, 0xeb, 0xd4),
            (0x5c, 0x6a, 0x72),
            (0x8d, 0xa1, 0x01),
        ),
    ] {
        choose(&app, mode);
        assert_eq!(dark(&app), mode == "dark");
        assert_eq!(rgb(theme.get_surface()), surface, "{mode} surface");
        assert_eq!(rgb(theme.get_page_bg()), page, "{mode} page background");
        // The palette's own foreground is what message bodies use.
        assert_eq!(
            rgb(app.global::<MessageColors>().get_foreground()),
            text,
            "{mode} text"
        );
        assert_eq!(rgb(theme.get_primary()), primary, "{mode} primary");

        // Every state of a primary button, with the label the app picks.
        for (state, fill) in [
            ("primary", theme.get_primary()),
            ("hover", theme.get_primary_hover()),
            ("pressed", theme.get_primary_pressed()),
        ] {
            let label = app
                .global::<ThemeUtilities>()
                .invoke_contrasting_foreground(fill);
            let ratio = contrast(label, fill);
            println!("{mode} primary button, {state}: {ratio:.2}");
            assert!(ratio >= 4.5, "{mode} {state} button label {ratio:.2}");
        }
        // Text on the surfaces, and non-text accents (focus rings, links).
        for (what, fg, bg, minimum) in [
            (
                "title on surface",
                theme.get_title(),
                theme.get_surface(),
                4.5,
            ),
            ("title on page", theme.get_title(), theme.get_page_bg(), 4.5),
            (
                "body on surface",
                theme.get_body(),
                theme.get_surface(),
                4.5,
            ),
            ("body on page", theme.get_body(), theme.get_page_bg(), 4.5),
            (
                "secondary on surface",
                theme.get_secondary(),
                theme.get_surface(),
                4.5,
            ),
            (
                "secondary on page",
                theme.get_secondary(),
                theme.get_page_bg(),
                4.5,
            ),
            (
                "muted on surface",
                theme.get_muted(),
                theme.get_surface(),
                3.0,
            ),
            (
                "faint on surface",
                theme.get_faint(),
                theme.get_surface(),
                3.0,
            ),
            ("faint on page", theme.get_faint(), theme.get_page_bg(), 3.0),
            (
                "placeholder on input",
                theme.get_placeholder(),
                theme.get_input_bg(),
                3.0,
            ),
            (
                "accent on surface",
                theme.get_accent(),
                theme.get_surface(),
                3.0,
            ),
            (
                "accent on page",
                theme.get_accent(),
                theme.get_page_bg(),
                3.0,
            ),
            (
                "accent on soft fill",
                theme.get_accent(),
                theme.get_accent_soft(),
                4.5,
            ),
        ] {
            let ratio = contrast(fg, bg);
            println!("{mode} {what}: {ratio:.2}");
            assert!(ratio >= minimum, "{mode} {what} {ratio:.2} < {minimum}");
        }
        // Message colors follow the preset.
        let colors = app.global::<MessageColors>();
        let ratio = contrast(colors.get_foreground(), colors.get_background());
        println!("{mode} message text: {ratio:.2}");
        assert!(ratio >= 4.5, "{mode} message text {ratio:.2}");
        let ratio = contrast(colors.get_link(), colors.get_background());
        println!("{mode} message link: {ratio:.2}");
        assert!(ratio >= 4.5, "{mode} message link {ratio:.2}");
    }
}
