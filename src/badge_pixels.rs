//! The pixels of the unread mark where the app draws it itself: on the
//! tray icon. On Linux a disc with the number on it in the desktop's accent
//! colour, widened into a pill for longer numbers; the macOS menu bar gets a
//! plain dot, which is a disc with no text. The digits come from a text
//! renderer as a coverage mask; this sizes them, centres them and lays them
//! on the badge.

#[cfg(all(linux_desktop, not(feature = "flatpak")))]
pub(crate) mod text;

/// The badge's colours, as red, green, blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    pub(crate) disc: [u8; 3],
    pub(crate) text: [u8; 3],
}

/// What the badge says for `count`: the number, or 99+ beyond what fits.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn label(count: u32) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// The height of the font for `characters` characters on a badge `height`
/// pixels tall: 11 sixteenths of the badge for one character and 10 for
/// more.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn font_height(height: usize, characters: usize) -> usize {
    let sixteenths = if characters > 1 { 10 } else { 11 };
    (height * sixteenths + 8) / 16
}

/// How wide a badge `height` pixels tall is for text `extent` pixels wide:
/// wide enough that the text fills three quarters of it, from a disc up to
/// `max_width`.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn badge_width(extent: f32, height: usize, max_width: usize) -> usize {
    ((extent * 4.0 / 3.0).ceil() as usize).clamp(height, max_width.max(height))
}

/// Whether text `extent` pixels wide fits a badge `width` pixels wide as it
/// is, in three quarters of it.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn fits(extent: f32, width: usize) -> bool {
    extent * 4.0 <= width as f32 * 3.0
}

/// Whether text `extent` pixels wide fits a badge `width` pixels wide once
/// narrowed, in thirteen sixteenths of it. Text is narrowed rather than
/// shrunk, since 99+ on a 16 pixel disc would otherwise be 5 pixels tall.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn fits_narrowed(extent: f32, width: usize) -> bool {
    extent * 16.0 <= width as f32 * 13.0
}

/// `text`, a coverage mask `width` by `height` pixels, moved by whole pixels
/// so its ink sits in the middle. The text renderer centres the line box,
/// whose room for descenders leaves digits low.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn centre(width: usize, height: usize, text: &[u8]) -> Vec<u8> {
    debug_assert_eq!(text.len(), width * height);
    let inked = |index: usize| text[index] > 0;
    let rows: Vec<usize> = (0..height)
        .filter(|&y| (0..width).any(|x| inked(y * width + x)))
        .collect();
    let columns: Vec<usize> = (0..width)
        .filter(|&x| (0..height).any(|y| inked(y * width + x)))
        .collect();
    let (Some(top), Some(bottom), Some(left), Some(right)) =
        (rows.first(), rows.last(), columns.first(), columns.last())
    else {
        return text.to_vec();
    };
    // How far the ink's middle lies from the box's, in half pixels.
    let shift =
        |extent: usize, low: usize, high: usize| (extent as f32 - (low + high + 1) as f32) / 2.0;
    let (dx, dy) = (
        shift(width, *left, *right).round() as isize,
        shift(height, *top, *bottom).round() as isize,
    );
    let mut centred = vec![0; width * height];
    for y in 0..height {
        for x in 0..width {
            let (Some(to_x), Some(to_y)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
            else {
                continue;
            };
            if to_x < width && to_y < height {
                centred[to_y * width + to_x] = text[y * width + x];
            }
        }
    }
    centred
}

/// The relative luminance of the sRGB colour `colour`, as the Web Content
/// Accessibility Guidelines define it.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn luminance(colour: [u8; 3]) -> f32 {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let [red, green, blue] = colour.map(linear);
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// The contrast ratio between two colours, from 1 to 21.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn contrast(one: [u8; 3], other: [u8; 3]) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// A badge in `accent`, with whichever of black and white text stands out
/// more on it, by the contrast ratio of the Web Content Accessibility
/// Guidelines.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn on_accent(accent: [u8; 3]) -> Palette {
    Palette {
        disc: accent,
        text: if contrast(accent, [0xff; 3]) > contrast(accent, [0; 3]) {
            [0xff; 3]
        } else {
            [0; 3]
        },
    }
}

/// The colour of the tray's silhouette on a dark panel, or a light one: near
/// white, or near black, each at least 3 to 1 against the panels of the
/// desktops, which is what the Guidelines ask of graphics.
pub(crate) fn silhouette_ink(dark: bool) -> [u8; 3] {
    if dark { [0xee; 3] } else { [0x22; 3] }
}

/// The desktop's colour scheme, as the settings portal reports it.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorScheme {
    NoPreference,
    PreferDark,
    PreferLight,
}

/// Whether the tray's panel is dark on the desktop named in
/// `XDG_CURRENT_DESKTOP` (a colon-separated list) with colour scheme `scheme`.
/// GNOME's top bar is dark in both schemes, and stock GNOME reports light or
/// no preference, so it is dark whatever the scheme says, unless KDE is named
/// too. KDE Plasma's panel is as dark as `plasma`, the background its theme
/// gives it: Fedora's is dark under a light scheme. Other panels, and
/// Plasma's in a theme without colours, follow the scheme.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn panel_is_dark(desktop: &str, scheme: ColorScheme, plasma: Option<[u8; 3]>) -> bool {
    if is_plasma(desktop) {
        if let Some(panel) = plasma {
            return contrast(panel, silhouette_ink(true)) > contrast(panel, silhouette_ink(false));
        }
    } else if names(desktop, "gnome") {
        return true;
    }
    scheme == ColorScheme::PreferDark
}

/// Whether `desktop`, as `XDG_CURRENT_DESKTOP` names it, is KDE Plasma.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn is_plasma(desktop: &str) -> bool {
    names(desktop, "kde")
}

#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
fn names(desktop: &str, name: &str) -> bool {
    desktop
        .split(':')
        .any(|part| part.to_ascii_lowercase().contains(name))
}

/// `icon`, RGBA, in `ink`, with the alpha it had.
pub(crate) fn recolour(icon: &[u8], ink: [u8; 3]) -> Vec<u8> {
    icon.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[_, _, _, alpha]| [ink[0], ink[1], ink[2], alpha])
        .collect()
}

/// What a tray icon's badge `height` pixels tall says for `count`. At 16
/// pixels or more it says what `label` says. On smaller ones
/// two digits blur into each other, so 9+ stands for more; the tooltip has
/// the number.
#[cfg(any(test, all(linux_desktop, not(feature = "flatpak"))))]
pub(crate) fn tray_label(count: u32, height: usize) -> String {
    if height >= 16 {
        label(count)
    } else if count > 9 {
        "9+".to_owned()
    } else {
        count.to_string()
    }
}

/// The count on an icon.
pub(crate) struct Badge {
    /// Its width and height in pixels: a disc for one digit, a pill for
    /// more, as wide as the icon at most.
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// How much its text covers each of its pixels, row by row.
    pub(crate) text: Vec<u8>,
    pub(crate) palette: Palette,
    /// The room cleared on the icon around it, in pixels.
    pub(crate) gap: f32,
}

/// `icon`, `size` pixels square in RGBA with straight alpha, with `badge` in
/// its top right corner, where KDE Plasma puts the counts of its own icons.
pub(crate) fn draw(icon: &[u8], size: usize, badge: &Badge) -> Vec<u8> {
    debug_assert_eq!(icon.len(), size * size * 4);
    debug_assert!(badge.width <= size && badge.height <= size && badge.height <= badge.width);
    debug_assert_eq!(badge.text.len(), badge.width * badge.height);
    let left = size - badge.width;
    let radius = badge.height as f32 / 2.0;
    // The line along the pill's middle that its edge keeps `radius` from.
    let (start, end) = (left as f32 + radius, size as f32 - radius);
    let mut pixels = icon.to_vec();
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index % size, index / size);
        let (centre_x, centre_y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = (centre_x - centre_x.clamp(start, end), centre_y - radius);
        // How far the pixel's middle lies outside the badge's edge.
        let outside = (dx * dx + dy * dy).sqrt() - radius;
        let badge_alpha = (0.5 - outside).clamp(0.0, 1.0);
        let kept = if badge.gap > 0.0 {
            (outside - badge.gap + 0.5).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if badge_alpha == 0.0 && kept == 1.0 {
            continue;
        }
        let ink = if x >= left && y < badge.height {
            f32::from(badge.text[y * badge.width + x - left]) / 255.0
        } else {
            0.0
        };
        let icon_alpha = f32::from(pixel[3]) / 255.0 * kept;
        // The badge over what is left of the icon, each weighted by its share
        // of the result: all the badge's where nothing is under it.
        let alpha = badge_alpha + icon_alpha * (1.0 - badge_alpha);
        let (badge_share, icon_share) = if alpha > 0.0 {
            (
                badge_alpha / alpha,
                icon_alpha * (1.0 - badge_alpha) / alpha,
            )
        } else {
            (0.0, 0.0)
        };
        for (channel, (disc, text)) in pixel
            .iter_mut()
            .zip(badge.palette.disc.iter().zip(badge.palette.text.iter()))
        {
            let colour = f32::from(*disc) * (1.0 - ink) + f32::from(*text) * ink;
            *channel = (colour * badge_share + f32::from(*channel) * icon_share)
                .round()
                .min(255.0) as u8;
        }
        pixel[3] = (alpha * 255.0).round() as u8;
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::{
        Badge, ColorScheme, Palette, badge_width, centre, contrast, draw, fits, fits_narrowed,
        font_height, label, on_accent, panel_is_dark, recolour, silhouette_ink, tray_label,
    };

    const DARK_ACCENT: Palette = Palette {
        disc: [0x4c, 0xc2, 0xff],
        text: [0, 0, 0],
    };

    #[test]
    fn counts_beyond_two_digits_read_99_plus() {
        assert_eq!(label(1), "1");
        assert_eq!(label(42), "42");
        assert_eq!(label(99), "99");
        assert_eq!(label(100), "99+");
        assert_eq!(label(u32::MAX), "99+");
    }

    #[test]
    fn a_full_width_badge_is_a_disc_with_the_text_in_its_colour() {
        let size = 16;
        let mut text = vec![0_u8; size * size];
        // A text pixel at the centre, half covered beside it.
        text[8 * size + 8] = 255;
        text[8 * size + 9] = 128;
        let badge = Badge {
            width: size,
            height: size,
            text,
            palette: DARK_ACCENT,
            gap: 0.0,
        };
        let pixels = draw(&vec![0; size * size * 4], size, &badge);
        let at = |x: usize, y: usize| &pixels[(y * size + x) * 4..][..4];

        // Corners lie outside the disc; its middle is opaque.
        assert_eq!(at(0, 0)[3], 0);
        assert_eq!(at(15, 15)[3], 0);
        assert_eq!(at(4, 8), &[0x4c, 0xc2, 0xff, 255]);
        assert_eq!(at(8, 8), &[0, 0, 0, 255]);
        let blended = at(9, 8);
        assert!(blended[0] > 0 && blended[0] < 0x4c, "{blended:?}");
        // The edge fades instead of stepping, all the way round.
        for edge in [at(0, 8)[3], at(8, 0)[3], at(15, 8)[3], at(8, 15)[3]] {
            assert!(edge > 0 && edge < 255, "{edge}");
        }
    }

    #[test]
    fn text_moves_to_the_middle_by_whole_pixels() {
        let size = 16;
        let mut text = vec![0_u8; size * size];
        // A 4 by 6 block of ink in rows 6 to 11, columns 3 to 6: low and left.
        for y in 6..12 {
            for x in 3..7 {
                text[y * size + x] = 200;
            }
        }
        text[6 * size + 3] = 90;
        let centred = centre(size, size, &text);
        let inked: Vec<(usize, usize)> = (0..size * size)
            .filter(|&index| centred[index] > 0)
            .map(|index| (index % size, index / size))
            .collect();
        assert_eq!(inked.len(), 24);
        assert_eq!(inked.first(), Some(&(6, 5)));
        assert_eq!(inked.last(), Some(&(9, 10)));
        // Coverage moves with its pixel.
        assert_eq!(centred[5 * size + 6], 90);
        // Nothing to centre stays as it was.
        assert_eq!(
            centre(size, size, &vec![0; size * size]),
            vec![0; size * size]
        );
    }

    #[test]
    fn text_centres_in_a_wide_badge() {
        let (width, height) = (16, 11);
        let mut text = vec![0_u8; width * height];
        // Two columns of ink at the left edge, rows 2 to 8.
        for y in 2..9 {
            text[y * width] = 255;
            text[y * width + 1] = 255;
        }
        let centred = centre(width, height, &text);
        let inked: Vec<(usize, usize)> = (0..width * height)
            .filter(|&index| centred[index] > 0)
            .map(|index| (index % width, index / width))
            .collect();
        assert_eq!(inked.first(), Some(&(7, 2)));
        assert_eq!(inked.last(), Some(&(8, 8)));
    }

    #[test]
    fn accents_get_the_text_colour_that_stands_out_more() {
        // A light accent takes black text, a dark one white.
        assert_eq!(on_accent([0x4c, 0xc2, 0xff]).text, [0; 3]);
        assert_eq!(on_accent([0x00, 0x67, 0xc0]).text, [0xff; 3]);
        // GNOME's default blue and KDE Plasma's Breeze blue.
        assert_eq!(on_accent([0x35, 0x84, 0xe4]).text, [0; 3]);
        assert_eq!(on_accent([0x3d, 0xae, 0xe9]).text, [0; 3]);
        // Purple and deep red read better in white.
        assert_eq!(on_accent([0x91, 0x41, 0xac]).text, [0xff; 3]);
        assert_eq!(on_accent([0xc0, 0x1c, 0x28]).text, [0xff; 3]);
        assert_eq!(on_accent([0x35, 0x84, 0xe4]).disc, [0x35, 0x84, 0xe4]);
    }

    const RED: [u8; 4] = [0xd0, 0x30, 0x20, 255];
    const LIGHT_ACCENT: Palette = Palette {
        disc: [0x00, 0x67, 0xc0],
        text: [0xff, 0xff, 0xff],
    };

    fn opaque_icon(size: usize) -> Vec<u8> {
        RED.repeat(size * size)
    }

    #[test]
    fn text_sizes_follow_the_badge() {
        // One digit at 11 sixteenths of the badge, more at 10.
        assert_eq!(font_height(16, 1), 11);
        assert_eq!(font_height(16, 3), 10);
        assert_eq!(font_height(13, 1), 9);
        assert_eq!(font_height(13, 2), 8);
        // The text fills three quarters of the badge, which grows from a
        // disc to a pill and stops at the widest it may be.
        assert_eq!(badge_width(7.0, 13, 16), 13);
        assert_eq!(badge_width(11.0, 13, 16), 15);
        assert_eq!(badge_width(20.0, 13, 16), 16);
        assert!(fits(9.0, 12) && !fits(9.5, 12));
        assert!(fits_narrowed(13.0, 16) && !fits_narrowed(13.5, 16));
    }

    #[test]
    fn small_tray_badges_count_to_9() {
        // 100 % scale: a 16 pixel icon with a 13 pixel badge.
        let small: Vec<String> = [1, 9, 10, 42, 120]
            .into_iter()
            .map(|count| tray_label(count, 13))
            .collect();
        assert_eq!(small, ["1", "9", "9+", "9+", "9+"]);
        // From 150 %, as big as the largest badges.
        let large: Vec<String> = [1, 9, 10, 99, 100]
            .into_iter()
            .map(|count| tray_label(count, 16))
            .collect();
        assert_eq!(large, ["1", "9", "10", "99", "99+"]);
    }

    #[test]
    fn one_digit_sits_on_a_disc_at_the_top_right() {
        let size = 16;
        let mut text = vec![0_u8; 11 * 11];
        text[5 * 11 + 5] = 255;
        let badge = Badge {
            width: 11,
            height: 11,
            text,
            palette: LIGHT_ACCENT,
            gap: 0.0,
        };
        let pixels = draw(&opaque_icon(size), size, &badge);
        let at = |x: usize, y: usize| &pixels[(y * size + x) * 4..][..4];

        // The icon stays where the disc doesn't reach: below it, left of it
        // and in the box's corners.
        assert_eq!(at(0, 15), RED);
        assert_eq!(at(4, 2), RED);
        assert_eq!(at(5, 0), RED);
        assert_eq!(at(15, 10), RED);
        // The disc's middle, and its text.
        assert_eq!(at(13, 5), &[0x00, 0x67, 0xc0, 255]);
        assert_eq!(at(10, 5), &[0xff, 0xff, 0xff, 255]);
        // Its edge blends into the icon, which stays opaque underneath.
        let edge = at(14, 1);
        assert_eq!(edge[3], 255);
        assert!(edge[0] > 0 && edge[0] < 0xd0, "{edge:?}");
    }

    #[test]
    fn longer_counts_widen_the_badge_into_a_pill() {
        let size = 16;
        let badge = Badge {
            width: 16,
            height: 11,
            text: vec![0; 16 * 11],
            palette: LIGHT_ACCENT,
            gap: 0.0,
        };
        let pixels = draw(&opaque_icon(size), size, &badge);
        let at = |x: usize, y: usize| &pixels[(y * size + x) * 4..][..4];
        let disc = [0x00, 0x67, 0xc0, 255];
        // Straight along the top and bottom, round at both ends.
        assert_eq!(at(8, 0), disc);
        assert_eq!(at(8, 10), disc);
        assert_eq!(at(0, 5), disc);
        assert_eq!(at(15, 5), disc);
        assert_eq!(at(0, 0), RED);
        assert_eq!(at(15, 10), RED);
        assert_eq!(at(8, 11), RED);
    }

    #[test]
    fn a_gap_clears_the_icon_around_the_badge() {
        let size = 16;
        let badge = |gap| Badge {
            width: 11,
            height: 11,
            text: vec![0; 11 * 11],
            palette: LIGHT_ACCENT,
            gap,
        };
        let icon = opaque_icon(size);
        let plain = draw(&icon, size, &badge(0.0));
        let cut = draw(&icon, size, &badge(1.0));
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[(y * size + x) * 4 + 3];
        // Just past the disc's edge the icon is gone, showing what is behind.
        assert_eq!(alpha(&plain, 13, 0), 255);
        assert!(alpha(&cut, 13, 0) < 128, "{}", alpha(&cut, 13, 0));
        assert_eq!(&cut[(13 * 4)..][..3], &[0x00, 0x67, 0xc0]);
        assert_eq!(alpha(&cut, 4, 5), 0);
        // Further out it stays.
        assert_eq!(&cut[(15 * size + 2) * 4..][..4], RED);
        assert_eq!(&cut[(12 * size + 10) * 4..][..4], RED);
    }

    #[test]
    fn silhouettes_contrast_with_their_panels() {
        // Dark panels (Breeze Dark, Adwaita's top bar, a dark menu bar) and
        // light ones (Breeze Light, a light menu bar).
        for panel in [
            [0x00; 3],
            [0x1d; 3],
            [0x24; 3],
            [0x2d; 3],
            [0x31, 0x36, 0x3b],
        ] {
            assert!(contrast(silhouette_ink(true), panel) >= 3.0, "{panel:?}");
        }
        for panel in [[0xff; 3], [0xeb; 3], [0xef, 0xf0, 0xf1], [0xdc; 3]] {
            assert!(contrast(silhouette_ink(false), panel) >= 3.0, "{panel:?}");
        }
        // Each ink disappears on the other kind of panel.
        assert!(contrast(silhouette_ink(false), [0x24; 3]) < 3.0);
        assert!(contrast(silhouette_ink(true), [0xeb; 3]) < 3.0);
        assert_eq!(contrast([0; 3], [0xff; 3]).round(), 21.0);
    }

    #[test]
    fn recolouring_changes_the_ink_and_keeps_the_alpha() {
        let icon = [0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 128];
        assert_eq!(
            recolour(&icon, [10, 20, 30]),
            [10, 20, 30, 255, 10, 20, 30, 0, 10, 20, 30, 128]
        );
    }

    #[test]
    fn gnomes_top_bar_is_dark_whatever_the_scheme() {
        use ColorScheme::{NoPreference, PreferDark, PreferLight};
        // Stock GNOME reports no preference or light, and still has a dark bar.
        for desktop in [
            "GNOME",
            "gnome",
            "ubuntu:GNOME",
            "GNOME-Classic:GNOME",
            "Unity:GNOME",
        ] {
            for scheme in [NoPreference, PreferLight, PreferDark] {
                assert!(panel_is_dark(desktop, scheme, None), "{desktop} {scheme:?}");
            }
        }
        // KDE's panel follows the scheme, even where GNOME is also named.
        assert!(!panel_is_dark("KDE", PreferLight, None));
        assert!(!panel_is_dark("KDE", NoPreference, None));
        assert!(panel_is_dark("KDE", PreferDark, None));
        assert!(!panel_is_dark("GNOME:KDE", PreferLight, None));
        assert!(panel_is_dark("gnome:kde", PreferDark, None));
        // So does that of a desktop that is not known.
        for desktop in ["", "XFCE", "X-Cinnamon", "sway"] {
            assert!(!panel_is_dark(desktop, PreferLight, None), "{desktop:?}");
            assert!(!panel_is_dark(desktop, NoPreference, None), "{desktop:?}");
            assert!(panel_is_dark(desktop, PreferDark, None), "{desktop:?}");
        }
    }

    #[test]
    fn plasmas_panel_is_as_dark_as_its_theme() {
        use ColorScheme::{NoPreference, PreferDark, PreferLight};
        // Breeze Dark and Breeze Light.
        let (dark, light) = (Some([32, 35, 38]), Some([239, 240, 241]));
        for scheme in [NoPreference, PreferLight, PreferDark] {
            assert!(panel_is_dark("KDE", scheme, dark), "{scheme:?}");
            assert!(!panel_is_dark("KDE", scheme, light), "{scheme:?}");
        }
        // Plasma's theme says nothing about another desktop's panel.
        assert!(panel_is_dark("GNOME", PreferLight, light));
        assert!(!panel_is_dark("XFCE", PreferLight, dark));
    }
}
