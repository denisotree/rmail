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
        // Text on every background it can sit on: 4.5:1.
        let backgrounds = [
            ("surface", theme.get_surface()),
            ("page", theme.get_page_bg()),
            ("input", theme.get_input_bg()),
        ];
        let text = [
            ("title", theme.get_title()),
            ("body", theme.get_body()),
            ("secondary", theme.get_secondary()),
            ("muted", theme.get_muted()),
            ("faint", theme.get_faint()),
            ("placeholder", theme.get_placeholder()),
        ];
        // Control outlines (buttons, inputs) and the focus accent: 3:1.
        let outlines = [
            ("control-border", theme.get_control_border()),
            ("input-border", theme.get_input_border()),
            ("accent", theme.get_accent()),
        ];
        let mut checks = Vec::new();
        for (bg_name, bg) in backgrounds {
            for (name, fg) in text {
                checks.push((format!("{name} on {bg_name}"), fg, bg, 4.5));
            }
            for (name, fg) in outlines {
                checks.push((format!("{name} on {bg_name}"), fg, bg, 3.0));
            }
        }
        checks.push((
            "accent on soft fill".to_owned(),
            theme.get_accent(),
            theme.get_accent_soft(),
            4.5,
        ));
        let mut failures = Vec::new();
        for (what, fg, bg, minimum) in checks {
            let ratio = contrast(fg, bg);
            println!("{mode} {what}: {ratio:.2}");
            if ratio < minimum {
                failures.push(format!("{mode} {what} {ratio:.2} < {minimum}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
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

fn hex(color: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        color.red(),
        color.green(),
        color.blue()
    )
}

/// The Everforest-only branches must not move any other palette: Classic keeps
/// its literal values, and a derived preset keeps deriving from its text.
#[test]
fn other_presets_keep_their_tokens() {
    slint::platform::set_platform(Box::new(Headless)).ok();
    let app = AppWindow::new().unwrap();
    let theme = app.global::<AppTheme>();
    let white = Color::from_rgb_u8(255, 255, 255);

    theme.set_preset("default".into());
    for (mode, expected) in [
        (
            "light",
            [
                ("title", "#202120"),
                ("heading", "#30312f"),
                ("body", "#4b4c49"),
                ("secondary", "#72736f"),
                ("muted", "#888985"),
                ("faint", "#949591"),
                ("placeholder", "#90918d"),
                ("accent", "#0969da"),
                ("control-border", "#d2d3d0"),
                ("input-border", "#cccdca"),
            ],
        ),
        (
            "dark",
            [
                ("title", "#f3f3f2"),
                ("heading", "#e4e4e2"),
                ("body", "#c5c6c3"),
                ("secondary", "#a0a19e"),
                ("muted", "#80817e"),
                ("faint", "#737471"),
                ("placeholder", "#747572"),
                ("accent", "#5ca3ff"),
                ("control-border", "#3a3b3c"),
                ("input-border", "#383a3b"),
            ],
        ),
    ] {
        choose(&app, mode);
        assert_eq!(dark(&app), mode == "dark");
        let actual = [
            ("title", theme.get_title()),
            ("heading", theme.get_heading()),
            ("body", theme.get_body()),
            ("secondary", theme.get_secondary()),
            ("muted", theme.get_muted()),
            ("faint", theme.get_faint()),
            ("placeholder", theme.get_placeholder()),
            ("accent", theme.get_accent()),
            ("control-border", theme.get_control_border()),
            ("input-border", theme.get_input_border()),
        ];
        for ((name, value), (expected_name, expected)) in actual.into_iter().zip(expected) {
            assert_eq!(name, expected_name);
            assert_eq!(hex(value), expected, "Classic {mode} {name}");
        }
        let link = app.global::<MessageColors>().get_link();
        let expected_link = if mode == "dark" {
            theme.get_dark_primary().mix(&white, 0.62)
        } else {
            theme.get_light_primary()
        };
        assert_eq!(rgb(link), rgb(expected_link), "Classic {mode} link");
    }

    // Teal derives from its foundation text, accent and link from its primary.
    theme.set_preset("teal".into());
    choose(&app, "light");
    assert!(!dark(&app));
    assert_eq!(rgb(theme.get_title()), rgb(theme.get_light_text()));
    assert_eq!(rgb(theme.get_accent()), rgb(theme.get_light_primary()));
    assert_eq!(rgb(theme.get_light_link()), rgb(theme.get_light_primary()));
    choose(&app, "dark");
    assert!(dark(&app));
    assert_eq!(rgb(theme.get_title()), rgb(theme.get_dark_text()));
    assert_eq!(hex(theme.get_light_primary()), "#006b7a");
}

/// The body of every `ThemePresetCard { ... }` in the source that is the
/// Everforest card, found by matching braces, so the card may span any number
/// of lines.
fn everforest_cards(source: &str) -> Vec<&str> {
    let mut cards = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("ThemePresetCard") {
        let after = &rest[at..];
        let Some(open) = after.find('{') else { break };
        // Match braces in code only: not those in a "string" (\" escapes
        // honoured) or in a `//` line comment.
        let bytes = after.as_bytes();
        let mut depth = 0usize;
        let mut end = None;
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += if bytes[i] == b'\\' { 2 } else { 1 };
                    }
                }
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let end = end.expect("a ThemePresetCard whose braces never close");
        if after[..end].contains("@tr(\"Everforest\")") {
            cards.push(&after[..end]);
        }
        rest = &after[end..];
    }
    cards
}

/// The dark and light hex values a preset card gives for one of its previews,
/// written `preview-<role>: AppTheme.dark ? #dddddd : #llllll;`.
fn swatch(card: &str, role: &str) -> (String, String) {
    let name = format!("preview-{role}");
    let marker = format!("{name}:");
    let start = card
        .find(&marker)
        .unwrap_or_else(|| panic!("the Everforest card has no `{name}` property:\n{card}"))
        + marker.len();
    let (value, _) = card[start..]
        .split_once(';')
        .unwrap_or_else(|| panic!("`{name}` is not ended by `;`"));
    let (condition, colors) = value
        .split_once('?')
        .unwrap_or_else(|| panic!("`{name}` is not `AppTheme.dark ? dark : light`: {value:?}"));
    assert_eq!(
        condition.trim(),
        "AppTheme.dark",
        "`{name}` must switch on AppTheme.dark"
    );
    let (dark, light) = colors
        .split_once(':')
        .unwrap_or_else(|| panic!("`{name}` has no `: light` branch: {value:?}"));
    let color = |branch: &str, which: &str| {
        let branch = branch.trim();
        assert!(
            branch.len() == 7
                && branch.starts_with('#')
                && branch[1..].chars().all(|c| c.is_ascii_hexdigit()),
            "`{name}` {which} is not a #rrggbb color: {branch:?}"
        );
        branch.to_ascii_lowercase()
    };
    (color(dark, "dark value"), color(light, "light value"))
}

/// The Everforest cards in the palette chooser show the palette's own colors.
#[test]
fn everforest_swatches_match_the_palette() {
    slint::platform::set_platform(Box::new(Headless)).ok();
    let app = AppWindow::new().unwrap();
    let theme = app.global::<AppTheme>();
    assert_eq!(theme.get_preset(), "everforest");

    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/ui/components/theme-editor.slint"
    ))
    .unwrap();
    let cards = everforest_cards(&source);
    assert_eq!(
        cards.len(),
        2,
        "one card for the wide and one for the compact layout"
    );

    for card in cards {
        for (role, dark_value, light_value) in [
            (
                "primary",
                theme.get_dark_primary(),
                theme.get_light_primary(),
            ),
            (
                "surface",
                theme.get_dark_surface(),
                theme.get_light_surface(),
            ),
            ("text", theme.get_dark_text(), theme.get_light_text()),
        ] {
            let (dark, light) = swatch(card, role);
            assert_eq!(dark, hex(dark_value), "dark {role} swatch");
            assert_eq!(light, hex(light_value), "light {role} swatch");
        }
        // The page color has no per-scheme output; read it from the window.
        let (dark_page, light_page) = swatch(card, "page");
        choose(&app, "dark");
        assert!(dark(&app));
        assert_eq!(dark_page, hex(theme.get_page_bg()), "dark page swatch");
        choose(&app, "light");
        assert!(!dark(&app));
        assert_eq!(light_page, hex(theme.get_page_bg()), "light page swatch");
    }
}

/// The swatch reader's failures name what is wrong. (Slint itself refuses a
/// card missing a `;`, so these use text rather than the real source.)
#[test]
#[should_panic(expected = "`preview-text` is not ended by `;`")]
fn a_swatch_without_its_terminator_is_reported() {
    swatch("preview-text: AppTheme.dark ? #d3c6aa : #5c6a72 }", "text");
}

/// Braces in comments and strings do not end or extend a card.
#[test]
fn card_braces_inside_strings_and_comments_do_not_count() {
    let source = r#"
        ThemePresetCard { name: @tr("Everforest"); // }
            note: "} { \" }"; selected: x == "{}";
            chosen => { root.choose("everforest"); }
        }
        ThemePresetCard { name: @tr("Teal"); }
    "#;
    let cards = everforest_cards(source);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].starts_with("ThemePresetCard { name: @tr(\"Everforest\")"));
    assert!(
        cards[0].trim_end().ends_with("}\n        }"),
        "{:?}",
        cards[0]
    );
}
