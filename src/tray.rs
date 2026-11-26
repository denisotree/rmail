//! The tray icon: the envelope's silhouette, with the unread count on it, and
//! the count in its tooltip.
//!
//! The tray exists only while Settings has it on: turning it off drops the
//! item, which takes the icon out of the tray or the menu bar. The count
//! follows the one on the app icon, so the same setting turns it off. KDE
//! Plasma draws counts at the top right of icons, so the tray's goes there,
//! in the desktop's accent colour, and the macOS menu bar's gets the same
//! place in red. The Flatpak has no tray.
//!
//! The silhouette is black with only alpha to tell, which macOS tints for the
//! menu bar as a template image. Without a count that is the picture it gets;
//! with one the picture has colour in it, cannot be tinted, and so its
//! silhouette is drawn in the colour the menu bar's appearance asks for.
//! Linux has no tinting, so there the silhouette is always drawn, light on a
//! dark desktop and dark on a light one.
//!
//! It is drawn, and follows the desktop's colours, only once it is shown.

#[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
use crate::badge_pixels;
use crate::{AppWindow, tray_ui::RmailTray};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};

#[cfg(all(linux_desktop, not(feature = "flatpak")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

struct Tray {
    /// The item itself: dropping it takes the icon away.
    item: RmailTray,
    /// The tray's picture, under the count.
    icon: slint::Image,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// Unread mail the app icon counts, 0 for none, kept whether or not a
    /// tray is there to show it.
    static UNREAD: Cell<u32> = const { Cell::new(0) };
    /// Whether that counts conversations, as the mail list shows them,
    /// rather than messages.
    static CONVERSATIONS: Cell<bool> = const { Cell::new(false) };
    /// The tray follows the desktop's colours, from the first time it is
    /// shown.
    static FOLLOWING: Cell<bool> = const { Cell::new(false) };
}

/// Show the tray icon, or take it away: the one place that does either. It
/// is made when `shown` and the platform has a tray, and dropped, not just
/// hidden, when not, since Slint does not hide an item that was never
/// visible.
pub(crate) fn set_shown(app: &AppWindow, shown: bool, runtime: &tokio::runtime::Handle) {
    if !shown || cfg!(mobile) || !app.get_tray_supported() {
        #[cfg(target_os = "macos")]
        macos::forget_item();
        // The item is dropped after the borrow ends.
        let tray = TRAY.with(|slot| slot.borrow_mut().take());
        drop(tray);
        return;
    }
    if is_shown() {
        return;
    }
    let item = match RmailTray::new() {
        Ok(item) => item,
        Err(error) => {
            eprintln!("could not make the tray icon: {error}");
            return;
        }
    }
    ;
    let app_for_show = app.as_weak();
    item.on_show_window(move || {
        if let Some(app) = app_for_show.upgrade() {
            crate::window_controller::activate(&app, None);
        }
    });
    let app_for_quit = app.as_weak();
    item.on_quit_app(move || match app_for_quit.upgrade() {
        Some(app) => crate::window_controller::quit(&app),
        None => {
            let _ = slint::quit_event_loop();
        }
    });
    let icon = app.global::<crate::AppIcon>().get_tray_image();
    TRAY.with(|slot| *slot.borrow_mut() = Some(Tray { item, icon }));
    if !FOLLOWING.replace(true) {
        #[cfg(all(linux_desktop, not(feature = "flatpak")))]
        linux::follow_desktop(runtime);
    }
    #[cfg(not(all(linux_desktop, not(feature = "flatpak"))))]
    let _ = runtime;
    // Its item exists once the event loop runs, so this looks for it for a
    // while.
    #[cfg(target_os = "macos")]
    macos::watch_item();
    refresh();
}

/// Whether the tray icon is there.
pub(crate) fn is_shown() -> bool {
    TRAY.with(|slot| slot.borrow().is_some())
}

/// Show `count` unread conversations, or messages, or none.
pub(crate) fn show_unread(count: Option<u32>, conversations: bool) {
    UNREAD.set(count.unwrap_or(0));
    CONVERSATIONS.set(conversations);
    refresh();
}

/// Put the count and the picture on the tray, if it is there.
fn refresh() {
    let Some((item, icon)) = TRAY.with(|slot| {
        let slot = slot.borrow();
        let tray = slot.as_ref()?;
        Some((tray.item.clone_strong(), tray.icon.clone()))
    }) else {
        return;
    };
    let unread = UNREAD.get();
    item.set_unread(i32::try_from(unread).unwrap_or(i32::MAX));
    item.set_conversations(CONVERSATIONS.get());
    let picture = picture(&icon, unread);
    // The plain black silhouette is the one macOS can tint.
    #[cfg(target_os = "macos")]
    macos::set_template(picture.is_none());
    item.set_image(picture.unwrap_or(icon));
}

/// The red of the macOS dock badge, with white text.
#[cfg(target_os = "macos")]
const UNREAD_RED: badge_pixels::Palette = badge_pixels::Palette {
    disc: [0xff, 0x3b, 0x30],
    text: [0xff; 3],
};

/// `icon` with `unread` on it, or nothing to change: the tray's picture where
/// it is not drawn here.
fn picture(icon: &slint::Image, unread: u32) -> Option<slint::Image> {
    #[cfg(target_os = "macos")]
    return {
        // The picture without a count stays the template macOS tints. With
        // one, the badge is as high as three quarters of the picture, and
        // the label is the one that fits that height.
        let height = usize::try_from(icon.size().height).ok()? * 3 / 4;
        (unread > 0)
            .then(|| render(icon, unread, macos::dark_menu_bar(), UNREAD_RED, height))
            .flatten()
    };
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    return linux::picture(icon, unread);
    #[allow(unreachable_code)]
    {
        let _ = (icon, unread);
        None
    }
}

/// `icon`'s silhouette in the ink for a `dark` or a light panel, with `unread`
/// on it, in `palette`, if there is any. The badge is three quarters of the
/// picture high, at its top right, and says what fits a badge `label_height`
/// pixels high.
#[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
fn render(
    icon: &slint::Image,
    unread: u32,
    dark: bool,
    palette: badge_pixels::Palette,
    label_height: usize,
) -> Option<slint::Image> {
    let source = icon.to_rgba8()?;
    if source.height() != source.width() {
        return None;
    }
    let size = usize::try_from(source.width()).ok()?;
    let mut pixels = badge_pixels::recolour(source.as_bytes(), badge_pixels::silhouette_ink(dark));
    if unread > 0 {
        let height = size * 3 / 4;
        let label = badge_pixels::tray_label(unread, label_height);
        let (width, text) = badge_pixels::text::text_mask(&label, height, size)?;
        let badge = badge_pixels::Badge {
            width,
            height,
            text,
            palette,
            gap: (size as f32 / 32.0).max(1.0),
        };
        pixels = badge_pixels::draw(&pixels, size, &badge);
    }
    let size = u32::try_from(size).ok()?;
    let pixels =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, size, size);
    Some(slint::Image::from_rgba8(pixels))
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};
    use std::rc::Rc;

    struct Headless(Rc<MinimalSoftwareWindow>);

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    /// An app window on a platform with no screen, and a runtime for the
    /// tray, which needs the window's typeface for its count.
    fn headless() -> (AppWindow, tokio::runtime::Runtime) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window))).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        (AppWindow::new().unwrap(), runtime)
    }

    /// The tray item, if the tray is shown.
    fn item() -> Option<RmailTray> {
        TRAY.with(|slot| slot.borrow().as_ref().map(|tray| tray.item.clone_strong()))
    }

    #[test]
    fn toggling_icon_keeps_one_tray() {
        let (app, runtime) = headless();
        let runtime = runtime.handle();
        assert!(!is_shown());

        set_shown(&app, true, runtime);
        assert!(is_shown());
        let first = item().unwrap().as_weak();
        // Showing it again is not a second item.
        set_shown(&app, true, runtime);
        assert!(first.upgrade().is_some());

        // Off drops the item, rather than hiding it.
        set_shown(&app, false, runtime);
        assert!(!is_shown());
        assert!(first.upgrade().is_none(), "the first item was dropped");

        set_shown(&app, true, runtime);
        assert!(is_shown());
        let second = item().unwrap();
        // The count shows on the tray that came back.
        show_unread(Some(3), true);
        assert_eq!(second.get_unread(), 3);
        assert!(second.get_conversations());
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        let expected = picture(&icon, 3).unwrap_or(icon);
        assert_eq!(
            second.get_image().to_rgba8().unwrap().as_bytes(),
            expected.to_rgba8().unwrap().as_bytes()
        );

        // A platform with no tray never shows one.
        set_shown(&app, false, runtime);
        app.set_tray_supported(false);
        set_shown(&app, true, runtime);
        assert!(!is_shown());
    }

    /// The colour of the badge's disc, where this platform draws one.
    #[cfg(target_os = "macos")]
    const DISC: [u8; 3] = [0xff, 0x3b, 0x30];
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    const DISC: [u8; 3] = linux::DEFAULT_ACCENT;

    /// The pixels of `image` that are the badge's disc.
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn disc_pixels(image: &slint::Image) -> (u32, Vec<(u32, u32)>) {
        let pixels = image.to_rgba8().unwrap();
        let size = pixels.width();
        assert_eq!(pixels.height(), size, "the picture stays square");
        let near = |pixel: &slint::Rgba8Pixel| {
            pixel.a >= 128
                && [pixel.r, pixel.g, pixel.b]
                    .iter()
                    .zip(DISC)
                    .all(|(&channel, disc)| channel.abs_diff(disc) <= 24)
        };
        let found = (0..size)
            .flat_map(|y| (0..size).map(move |x| (x, y)))
            .filter(|&(x, y)| near(&pixels.as_slice()[(y * size + x) as usize]))
            .collect();
        (size, found)
    }

    #[test]
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn badge_labels_fit() {
        use slint::{Rgba8Pixel, SharedPixelBuffer};
        let (app, _runtime) = headless();
        // The picture the tray really has, and a bigger one, as hosts differ.
        let artwork = app.global::<crate::AppIcon>().get_tray_image();
        let bigger = slint::Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(64, 64));
        for icon in [artwork, bigger] {
            let size = icon.size().width;
            for unread in [0, 1, 9, 10, 99, 100, 12345] {
                let drawn = picture(&icon, unread);
                if unread == 0 {
                    // No count, no badge.
                    if let Some(image) = drawn {
                        assert!(disc_pixels(&image).1.is_empty(), "{size} px, none unread");
                    }
                    continue;
                }
                let image = drawn.unwrap_or_else(|| panic!("{size} px, {unread} unread: a badge"));
                let (width, found) = disc_pixels(&image);
                assert_eq!(width, size, "{size} px, {unread} unread: nothing out of bounds");
                assert!(!found.is_empty(), "{size} px, {unread} unread: a badge");
                // At the top right: no lower than three quarters of the
                // picture, as high as the top half's middle, and flush with
                // the right edge. A longer count widens the badge into a pill
                // that reaches across the picture to the left.
                assert!(
                    found.iter().all(|&(_, y)| y < size * 3 / 4),
                    "{size} px, {unread} unread: below the top three quarters"
                );
                assert!(
                    found.iter().any(|&(x, _)| x >= size - 3),
                    "{size} px, {unread} unread: not at the right edge"
                );
                let count = found.len() as u64;
                let down = found.iter().map(|&(_, y)| u64::from(y)).sum::<u64>() / count;
                assert!(down < u64::from(size) / 2, "{size} px, {unread} unread");
                // One digit stays a disc in the right half.
                if unread < 10 {
                    assert!(found.iter().all(|&(x, _)| x >= size / 4), "{size} px, {unread} unread");
                }
            }
        }
        // Beyond 99 the label says 99+ where the badge is large enough for
        // three characters, as the macOS menu bar's is, and 9+ at the 12
        // pixels of the smallest Linux tray.
        assert_eq!(badge_pixels::tray_label(100, 27), "99+");
        assert_eq!(badge_pixels::tray_label(100, 12), "9+");
    }

    /// How many pixels of `image` are opaque and in `ink`.
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn silhouette_pixels(image: &slint::Image, ink: [u8; 3]) -> usize {
        image
            .to_rgba8()
            .unwrap()
            .as_slice()
            .iter()
            .filter(|pixel| pixel.a == 255 && [pixel.r, pixel.g, pixel.b] == ink)
            .count()
    }

    #[test]
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn the_silhouette_is_drawn_for_the_panel_it_is_on() {
        use badge_pixels::{Palette, contrast, silhouette_ink};
        let (app, _runtime) = headless();
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        let palette = Palette {
            disc: DISC,
            text: [0xff; 3],
        };
        // Breeze Dark's panel and Breeze Light's.
        let panels = [(true, [0x31, 0x36, 0x3b]), (false, [0xef, 0xf0, 0xf1])];
        for unread in [0, 3] {
            let drawn = |dark| render(&icon, unread, dark, palette, 12).unwrap();
            for (dark, panel) in panels {
                let ink = silhouette_ink(dark);
                let image = drawn(dark);
                assert!(
                    silhouette_pixels(&image, ink) > 20,
                    "{unread} unread, dark {dark}: the envelope is in its ink"
                );
                assert_eq!(
                    silhouette_pixels(&image, silhouette_ink(!dark)),
                    0,
                    "{unread} unread, dark {dark}: and in no other"
                );
                assert!(contrast(ink, panel) >= 3.0, "dark {dark}");
            }
            // So the two differ.
            assert_ne!(
                drawn(true).to_rgba8().unwrap().as_bytes(),
                drawn(false).to_rgba8().unwrap().as_bytes()
            );
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_menu_bar_picture_is_a_template_only_without_a_count() {
        let (app, runtime) = headless();
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        // Black, with only alpha to tell, so that macOS tints it.
        assert!(picture(&icon, 0).is_none());
        set_shown(&app, true, runtime.handle());
        assert!(macos::TEMPLATE.get());
        // The red of a badge cannot be tinted, so that picture is not one,
        // and its silhouette is the ink of the menu bar's appearance, light
        // here, where no menu bar is to ask.
        show_unread(Some(3), false);
        assert!(!macos::TEMPLATE.get());
        let counted = item().unwrap().get_image();
        assert!(silhouette_pixels(&counted, badge_pixels::silhouette_ink(false)) > 20);
        show_unread(None, false);
        assert!(macos::TEMPLATE.get());
        // Three characters fit the badge, so 100 and more say 99+.
        let label = |unread| picture(&icon, unread).unwrap().to_rgba8().unwrap();
        assert_eq!(label(100).as_bytes(), label(12345).as_bytes());
        assert_ne!(label(99).as_bytes(), label(100).as_bytes());
        assert_ne!(label(9).as_bytes(), label(10).as_bytes());
    }

    #[test]
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    fn the_linux_tray_follows_the_colour_scheme_with_or_without_a_count() {
        let (app, _runtime) = headless();
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        for dark in [false, true] {
            linux::DARK.set(dark);
            for unread in [0, 3] {
                let image = picture(&icon, unread).expect("the silhouette is always drawn");
                let ink = badge_pixels::silhouette_ink(dark);
                assert!(silhouette_pixels(&image, ink) > 20, "dark {dark}, {unread}");
            }
        }
    }

    #[test]
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    fn the_count_goes_on_the_linux_tray_icon_and_comes_off_again() {
        let (app, runtime) = headless();
        set_shown(&app, true, runtime.handle());
        // The count is drawn on whatever picture the tray has; a plain grey
        // square of the size it was first drawn at keeps the checks below
        // about the count, not about the envelope.
        TRAY.with(|slot| {
            let grey = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                [200_u8, 200, 200, 255].repeat(64 * 64).as_slice(),
                64,
                64,
            );
            slot.borrow_mut().as_mut().unwrap().icon = slint::Image::from_rgba8(grey);
        });
        refresh();
        let tray = item().unwrap();
        let plain = tray.get_image().to_rgba8().unwrap();

        show_unread(Some(3), true);
        let counted = tray.get_image().to_rgba8().unwrap();
        assert_eq!(
            (counted.width(), counted.height()),
            (plain.width(), plain.height())
        );
        let at = |image: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, x: u32, y: u32| {
            image.as_slice()[(y * image.width() + x) as usize]
        };
        // The disc covers the top right corner; the bottom left stays the icon.
        assert_ne!(at(&counted, 52, 12), at(&plain, 52, 12));
        assert_eq!(at(&counted, 6, 58), at(&plain, 6, 58));
        // Its digit is drawn, black on the default blue, which the silhouette's
        // dark ink is not.
        let ink = (32..64)
            .flat_map(|x| (0..48).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let pixel = at(&counted, x, y);
                pixel.a > 200 && pixel.r < 20 && pixel.g < 20 && pixel.b < 20
            })
            .count();
        assert!(ink > 20, "{ink} pixels of the digit");

        show_unread(None, true);
        assert_eq!(tray.get_unread(), 0);
        assert_eq!(
            tray.get_image().to_rgba8().unwrap().as_bytes(),
            plain.as_bytes()
        );
    }
}
