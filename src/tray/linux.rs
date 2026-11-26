//! The Linux tray icon. StatusNotifierItem hosts scale the one picture the
//! tray sends to their icon size: 22 pixels in KDE Plasma's tray by default,
//! 16 with its small icons and in GNOME's top bar. So the count goes on the
//! full tray picture, sized to read at 16 pixels. The disc takes the
//! desktop's accent colour from the settings portal, and a gap keeps it apart
//! from the icon, as KDE Plasma's task manager draws counts. The silhouette
//! is light when the portal says the colour scheme is dark, and dark
//! otherwise, since a black one would vanish on a dark panel. The portal is
//! asked once the tray is shown.

use crate::badge_pixels;
use ashpd::desktop::{
    Color,
    settings::{ColorScheme, Settings},
};
use futures_util::StreamExt;
use std::cell::Cell;
use std::time::Duration;

/// The accent of desktops without one: GNOME's default blue.
pub(super) const DEFAULT_ACCENT: [u8; 3] = [0x35, 0x84, 0xe4];
/// How long the portal may take to answer before the default stays.
const PORTAL_TIMEOUT: Duration = Duration::from_secs(5);
/// How tall the badge is where trays show the picture smallest, 16 pixels:
/// three quarters of it, as on the picture.
const SMALLEST_BADGE: usize = 12;

thread_local! {
    /// The desktop's accent colour, once the portal told it.
    static ACCENT: Cell<Option<[u8; 3]>> = const { Cell::new(None) };
    /// Whether the desktop's colour scheme is dark, once the portal told it.
    pub(super) static DARK: Cell<bool> = const { Cell::new(false) };
}

/// `icon` in the ink of the desktop's colour scheme, with `unread` on it.
pub(super) fn picture(icon: &slint::Image, unread: u32) -> Option<slint::Image> {
    // What the badge says where it is smallest: 9+ beyond nine.
    super::render(
        icon,
        unread,
        DARK.get(),
        badge_pixels::on_accent(ACCENT.get().unwrap_or(DEFAULT_ACCENT)),
        SMALLEST_BADGE,
    )
}

/// Keep the count in the desktop's accent colour, and the silhouette in the
/// ink of its colour scheme, now and as they change.
pub(super) fn follow_desktop(runtime: &tokio::runtime::Handle) {
    runtime.spawn(follow_accent());
    runtime.spawn(follow_colour_scheme());
}

async fn follow_accent() {
    let Ok(Ok(settings)) = tokio::time::timeout(PORTAL_TIMEOUT, Settings::new()).await else {
        return;
    };
    if let Ok(Ok(accent)) = tokio::time::timeout(PORTAL_TIMEOUT, settings.accent_color()).await {
        accent_changed(&accent);
    }
    let Ok(Ok(mut changes)) =
        tokio::time::timeout(PORTAL_TIMEOUT, settings.receive_accent_color_changed()).await
    else {
        return;
    };
    while let Some(accent) = changes.next().await {
        accent_changed(&accent);
    }
}

async fn follow_colour_scheme() {
    let Ok(Ok(settings)) = tokio::time::timeout(PORTAL_TIMEOUT, Settings::new()).await else {
        return;
    };
    if let Ok(Ok(scheme)) = tokio::time::timeout(PORTAL_TIMEOUT, settings.color_scheme()).await {
        scheme_changed(scheme);
    }
    let Ok(Ok(mut changes)) =
        tokio::time::timeout(PORTAL_TIMEOUT, settings.receive_color_scheme_changed()).await
    else {
        return;
    };
    while let Some(scheme) = changes.next().await {
        scheme_changed(scheme);
    }
}

fn accent_changed(accent: &Color) {
    let accent = rgb(accent.red(), accent.green(), accent.blue());
    let _ = slint::invoke_from_event_loop(move || {
        ACCENT.set(accent);
        super::refresh();
    });
}

fn scheme_changed(scheme: ColorScheme) {
    let dark = matches!(scheme, ColorScheme::PreferDark);
    let _ = slint::invoke_from_event_loop(move || {
        DARK.set(dark);
        super::refresh();
    });
}

/// The accent as bytes. The portal gives values outside 0 to 1 for a
/// desktop without one.
fn rgb(red: f64, green: f64, blue: f64) -> Option<[u8; 3]> {
    let byte = |value: f64| {
        (0.0..=1.0)
            .contains(&value)
            .then(|| (value * 255.0).round() as u8)
    };
    Some([byte(red)?, byte(green)?, byte(blue)?])
}

#[cfg(test)]
mod tests {
    use super::rgb;

    #[test]
    fn colours_outside_the_range_mean_no_accent() {
        assert_eq!(rgb(0.2, 0.5, 1.0), Some([51, 128, 255]));
        assert_eq!(rgb(-1.0, -1.0, -1.0), None);
        assert_eq!(rgb(0.5, 1.5, 0.5), None);
    }
}
