//! The tray icon: the envelope's silhouette, with a mark for unread mail on
//! it, and the count in its tooltip.
//!
//! The tray exists only while Settings has it on: turning it off drops the
//! item, which takes the icon out of the tray or the menu bar. The mark
//! follows the count on the app icon, so the same setting turns it off. KDE
//! Plasma draws counts at the top right of icons, so the Linux tray's badge
//! goes there with the count, in the desktop's accent colour. The macOS menu
//! bar has no number: a small red dot at the top right says there is unread
//! mail, so the envelope stays whole, and the count is in the tooltip and on
//! the Dock. The Flatpak has no tray.
//!
//! The silhouette is black with only alpha to tell, which macOS tints for the
//! menu bar as a template image. Without unread mail that is the picture it
//! gets; with some the picture has colour in it, cannot be tinted, and so its
//! silhouette is drawn in the colour the menu bar's appearance asks for.
//! Linux has no tinting, so there the silhouette is always drawn, light on a
//! dark panel and dark on a light one.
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

/// Whether the menu says that Quit ends rmail for AI agents too.
pub(crate) fn set_agents(agents: bool) {
    TRAY.with(|slot| {
        if let Some(tray) = slot.borrow().as_ref() {
            tray.item.set_agents(agents);
        }
    });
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
    };
    let app_for_show = app.as_weak();
    item.on_show_window(move || {
        if let Some(app) = app_for_show.upgrade() {
            crate::window_controller::activate(&app, None);
        }
    });
    let app_for_quit = app.as_weak();
    item.on_quit_app(move || match app_for_quit.upgrade() {
        Some(app) => crate::window_controller::quit_completely(&app),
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
    #[cfg(target_os = "macos")]
    macos::recheck_item();
    let picture = picture(&icon, unread);
    // The plain black silhouette is the one macOS can tint.
    #[cfg(target_os = "macos")]
    macos::set_template(picture.is_none());
    item.set_image(picture.unwrap_or(icon));
}

/// The red of the macOS dock badge.
#[cfg(target_os = "macos")]
const UNREAD_RED: [u8; 3] = [0xff, 0x3b, 0x30];

/// What goes on the silhouette.
#[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
enum Mark {
    /// Nothing. The macOS menu bar has the template picture instead, so only
    /// its tests make this one.
    #[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
    Plain,
    /// A dot with no number in the top right corner, of this colour.
    #[cfg(target_os = "macos")]
    Dot([u8; 3]),
    /// A badge with the count at the top right, three quarters of the picture
    /// high, saying what fits a badge `label_height` pixels high.
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    Count {
        unread: u32,
        palette: badge_pixels::Palette,
        label_height: usize,
    },
}

/// `icon` with `unread` on it, or nothing to change: the tray's picture where
/// it is not drawn here.
fn picture(icon: &slint::Image, unread: u32) -> Option<slint::Image> {
    #[cfg(target_os = "macos")]
    return {
        // The picture without unread mail stays the template macOS tints.
        // With some it gets a dot and no number, which the tooltip and the
        // Dock carry, so the envelope stays whole.
        (unread > 0)
            .then(|| render(icon, macos::dark_menu_bar(), Mark::Dot(UNREAD_RED)))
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

/// `icon`'s silhouette in the ink for a `dark` or a light panel, with `mark`
/// on it.
#[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
fn render(icon: &slint::Image, dark: bool, mark: Mark) -> Option<slint::Image> {
    let source = icon.to_rgba8()?;
    if source.height() != source.width() {
        return None;
    }
    let size = usize::try_from(source.width()).ok()?;
    let mut pixels = badge_pixels::recolour(source.as_bytes(), badge_pixels::silhouette_ink(dark));
    let badge = match mark {
        #[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
        Mark::Plain => None,
        // A disc a third of the picture high with nothing on it.
        #[cfg(target_os = "macos")]
        Mark::Dot(disc) => {
            let height = size / 3;
            Some(badge_pixels::Badge {
                width: height,
                height,
                text: vec![0; height * height],
                palette: badge_pixels::Palette { disc, text: disc },
                gap: (size as f32 / 32.0).max(1.0),
            })
        }
        #[cfg(all(linux_desktop, not(feature = "flatpak")))]
        Mark::Count {
            unread,
            palette,
            label_height,
        } => {
            let height = size * 3 / 4;
            let label = badge_pixels::tray_label(unread, label_height);
            let (width, text) = badge_pixels::text::text_mask(&label, height, size)?;
            Some(badge_pixels::Badge {
                width,
                height,
                text,
                palette,
                gap: (size as f32 / 32.0).max(1.0),
            })
        }
    };
    if let Some(badge) = badge {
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
                assert_eq!(
                    width, size,
                    "{size} px, {unread} unread: nothing out of bounds"
                );
                assert!(!found.is_empty(), "{size} px, {unread} unread: a badge");
                #[cfg(target_os = "macos")]
                {
                    // Only a dot, in the top right quarter: the envelope
                    // stays whole, and there is no number on it.
                    assert!(
                        found.iter().all(|&(x, y)| x >= size / 2 && y < size / 2),
                        "{size} px, {unread} unread: outside the top right quarter"
                    );
                    let (top, bottom) = (
                        found.iter().map(|&(_, y)| y).min().unwrap(),
                        found.iter().map(|&(_, y)| y).max().unwrap(),
                    );
                    let height = bottom - top + 1;
                    assert!(
                        (size / 3 - 2..=size / 3 + 1).contains(&height),
                        "{size} px, {unread} unread: a dot of about a third, not {height}"
                    );
                    // Whatever the count: it is in the tooltip.
                    assert_eq!(
                        image.to_rgba8().unwrap().as_bytes(),
                        picture(&icon, 1).unwrap().to_rgba8().unwrap().as_bytes(),
                        "{size} px, {unread} unread: no number on the dot"
                    );
                }
                #[cfg(all(linux_desktop, not(feature = "flatpak")))]
                {
                    // At the top right: no lower than three quarters of the
                    // picture, as high as the top half's middle, and flush
                    // with the right edge. A longer count widens the badge
                    // into a pill that reaches across to the left.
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
                        assert!(
                            found.iter().all(|&(x, _)| x >= size / 4),
                            "{size} px, {unread} unread"
                        );
                    }
                }
            }
        }
        // The smallest Linux tray, 16 pixels, says 9+ beyond nine.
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

    /// The mark for `unread`: none for none, else the one this platform draws.
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn mark_for_test(unread: u32) -> Mark {
        if unread == 0 {
            return Mark::Plain;
        }
        #[cfg(target_os = "macos")]
        return Mark::Dot(DISC);
        #[cfg(all(linux_desktop, not(feature = "flatpak")))]
        return Mark::Count {
            unread,
            palette: badge_pixels::Palette {
                disc: DISC,
                text: [0xff; 3],
            },
            label_height: 12,
        };
    }

    #[test]
    #[cfg(any(target_os = "macos", all(linux_desktop, not(feature = "flatpak"))))]
    fn the_silhouette_is_drawn_for_the_panel_it_is_on() {
        use badge_pixels::{contrast, silhouette_ink};
        let (app, _runtime) = headless();
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        // Breeze Dark's panel and Breeze Light's.
        let panels = [(true, [0x31, 0x36, 0x3b]), (false, [0xef, 0xf0, 0xf1])];
        for unread in [0, 3] {
            let drawn = |dark| render(&icon, dark, mark_for_test(unread)).unwrap();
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
        // The dot does not count: the tooltip and the Dock do.
        let dot = |unread| picture(&icon, unread).unwrap().to_rgba8().unwrap();
        assert_eq!(dot(1).as_bytes(), dot(12345).as_bytes());
    }

    #[test]
    #[cfg(all(linux_desktop, not(feature = "flatpak")))]
    fn the_linux_tray_follows_the_panel_with_or_without_a_count() {
        use badge_pixels::ColorScheme;
        let (app, _runtime) = headless();
        let icon = app.global::<crate::AppIcon>().get_tray_image();
        // KDE's panel follows the colour scheme; GNOME's is dark in both.
        let cases = [
            ("KDE", ColorScheme::PreferLight, false),
            ("KDE", ColorScheme::PreferDark, true),
            ("GNOME", ColorScheme::NoPreference, true),
            ("ubuntu:GNOME", ColorScheme::PreferLight, true),
        ];
        for (desktop, scheme, dark) in cases {
            linux::DESKTOP.set(desktop.to_owned());
            linux::SCHEME.set(scheme);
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
