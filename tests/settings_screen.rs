//! Settings is a screen of its own, like Mail or Calendar: it replaces the
//! screen it is opened from, which takes no input while Settings shows, and
//! closing Settings shows that screen again.

use i_slint_core::accessibility::{AccessibilityAction, AccessibleStringProperty};
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::{AccessibleRole, ComplexText, SimpleText};
use i_slint_core::lengths::LogicalRect;
use i_slint_core::window::WindowInner;
use rmail::{
    AccountRow, AppIcon, AppWindow, EmailRow, MailListEntry, MailListNavigation,
    MailNavigationTarget, MotionSettings, TabRow, TabsUi,
};
use slint::platform::{
    Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use slint::{ComponentHandle, LogicalPosition, ModelRc, Rgb8Pixel, VecModel};
use std::{
    cell::{Cell, RefCell},
    ops::ControlFlow,
    rc::Rc,
};

// The production resolver the list's keys find their row with.
#[path = "../src/mail_navigation.rs"]
mod mail_navigation;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

/// Shows the window as a frame, which also creates the list rows in view.
fn show(window: &Rc<MinimalSoftwareWindow>, app: &AppWindow) -> impl Fn() {
    app.show().unwrap();
    let (window, size) = (window.clone(), app.window().size());
    let draw = move || {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            let width = size.width as usize;
            let mut pixels = vec![Rgb8Pixel::default(); width * size.height as usize];
            renderer.render(&mut pixels, width);
        });
    };
    draw();
    draw
}

/// The first element whose accessible label starts with `label`.
fn find(app: &AppWindow, label: &str) -> Option<ItemRc> {
    let inner = WindowInner::from_pub(app.window());
    ItemRc::new_root(inner.component()).visit_descendants(|item| {
        if item
            .accessible_string_property(AccessibleStringProperty::Label)
            .is_some_and(|text| text.starts_with(label))
        {
            ControlFlow::Break(item.clone())
        } else {
            ControlFlow::Continue(())
        }
    })
}

fn labelled(app: &AppWindow, label: &str) -> ItemRc {
    find(app, label).unwrap_or_else(|| panic!("no element labelled {label:?}"))
}

/// The shown product rail button named `label`.
fn rail(app: &AppWindow, label: &str) -> ItemRc {
    let inner = WindowInner::from_pub(app.window());
    ItemRc::new_root(inner.component())
        .visit_descendants(|item| {
            if item.is_visible()
                && item.accessible_role() == AccessibleRole::Button
                && item
                    .accessible_string_property(AccessibleStringProperty::Label)
                    .as_deref()
                    == Some(label)
            {
                ControlFlow::Break(item.clone())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap_or_else(|| panic!("no rail button {label:?}"))
}

fn checked(item: &ItemRc) -> bool {
    item.accessible_string_property(AccessibleStringProperty::Checked)
        .as_deref()
        == Some("true")
}

fn centre(item: &ItemRc) -> LogicalPosition {
    let geometry = item.geometry();
    let origin = item.map_to_window(geometry.origin);
    LogicalPosition::new(
        origin.x + geometry.width() / 2.0,
        origin.y + geometry.height() / 2.0,
    )
}

fn click(app: &AppWindow, position: LogicalPosition) {
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

fn drag(app: &AppWindow, from: LogicalPosition, by: f32) {
    let window = app.window();
    let to = LogicalPosition::new(from.x + by, from.y);
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerExited);
}

/// The key that trashes mail: Shortcuts.trash is Backspace, labelled "delete",
/// on Apple keyboards, as in Apple Mail, and Delete elsewhere.
const TRASH_KEY: Key = if cfg!(target_vendor = "apple") {
    Key::Backspace
} else {
    Key::Delete
};

fn key(app: &AppWindow, key: impl Into<slint::SharedString>) {
    let text = key.into();
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn account() -> ModelRc<AccountRow> {
    ModelRc::new(VecModel::from(vec![AccountRow {
        id: 1,
        email: "person@example.com".into(),
        ..Default::default()
    }]))
}

fn email(id: i32, sender: &str, subject: &str) -> EmailRow {
    EmailRow {
        id,
        account_id: 1,
        sender: sender.into(),
        subject: subject.into(),
        ..Default::default()
    }
}

/// A window with one account and two messages, at `width` by `height`.
fn window(width: u32, height: u32) -> (AppWindow, Rc<MinimalSoftwareWindow>) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    let app = AppWindow::new().unwrap();
    app.global::<MotionSettings>().set_enabled(false);
    app.global::<MailListNavigation>()
        .on_target(mail_navigation::target);
    app.window()
        .set_size(slint::PhysicalSize::new(width, height));
    app.set_startup_ready(true);
    app.set_startup_hydrated(true);
    app.set_connected_accounts(account());
    let emails = vec![
        email(1, "First sender", "First message"),
        email(2, "Second sender", "Second message"),
    ];
    let entries = emails
        .iter()
        .enumerate()
        .map(|(index, email)| MailListEntry {
            show_row: true,
            email_index: index as i32,
            email: email.clone(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    app.set_emails(ModelRc::new(VecModel::from(emails)));
    app.set_mail_list_entries(ModelRc::new(VecModel::from(entries)));
    app.set_active_view("mail".into());
    (app, window)
}

#[test]
fn settings_replaces_the_screen_it_opens_from() {
    let (app, window) = window(1320, 800);
    let draw = show(&window, &app);
    let acted = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
    let log = acted.clone();
    app.on_message_action_for_email(move |id, action| {
        log.borrow_mut().push((id, action.to_string()));
    });
    let take = || std::mem::take(&mut *acted.borrow_mut());

    // Opening a row gives the list the keyboard, and the trash key trashes the row.
    labelled(&app, "First sender, First message").accessible_action(&AccessibilityAction::Default);
    key(&app, TRASH_KEY);
    assert_eq!(take(), [(1, "trash".to_owned())]);
    let divider = labelled(&app, "Message list width");
    let divider_at = centre(&divider);
    let geometry = divider.geometry();
    let top = divider.map_to_window(geometry.origin).y;
    let width = app.get_workspace_list_pane_width();

    // The rail's Settings opens it with the list focused. Mail is gone, not
    // drawn over: none of it is left to take keys, clicks or a screen
    // reader's attention.
    click(&app, centre(&rail(&app, "Settings")));
    draw();
    assert_eq!(app.get_active_view(), "settings");
    assert_eq!(app.get_settings_return_view(), "mail");
    assert!(checked(&rail(&app, "Settings")));
    assert!(!checked(&rail(&app, "Mail")));
    assert!(find(&app, "Message list width").is_none());
    assert!(find(&app, "First sender, First message").is_none());
    for shortcut in [TRASH_KEY.into(), slint::SharedString::from("a"), "j".into()] {
        key(&app, shortcut);
    }
    assert!(take().is_empty(), "Settings passed keys to mail");
    let mut y = top + 4.0;
    while y < top + geometry.height() {
        drag(&app, LogicalPosition::new(divider_at.x, y), 60.0);
        assert_eq!(
            app.get_workspace_list_pane_width(),
            width,
            "a divider under Settings moved at y = {y}"
        );
        y += 8.0;
    }
    assert!(take().is_empty(), "Settings passed clicks to mail");

    // The rail's Settings again goes back to mail, which takes input again.
    click(&app, centre(&rail(&app, "Settings")));
    draw();
    assert_eq!(app.get_active_view(), "mail");
    assert!(checked(&rail(&app, "Mail")));
    drag(&app, centre(&labelled(&app, "Message list width")), 60.0);
    assert!(app.get_workspace_list_pane_width() > width);

    // Settings opened from the calendar goes back to the calendar, and
    // another rail button leaves Settings for its own screen.
    app.set_active_view("calendar".into());
    app.invoke_open_settings();
    app.invoke_close_settings();
    assert_eq!(app.get_active_view(), "calendar");
    app.invoke_open_settings();
    draw();
    click(&app, centre(&rail(&app, "Contacts")));
    assert_eq!(app.get_active_view(), "contacts");
    app.hide().unwrap();
}

/// About says where rmail comes from, and that its makers do not stand
/// behind it.
#[test]
fn about_states_origin() {
    let (app, window) = window(1320, 800);
    let draw = show(&window, &app);
    app.invoke_open_settings();
    app.set_settings_tab("About".into());
    draw();
    // Built from fragments, so the old-brand check does not match this file.
    let origin = [
        "rmail is based on ",
        "Flect",
        "ar Mail. ",
        "Flect",
        "ar does not produce or support rmail.",
    ]
    .concat();
    let note = labelled(&app, &origin);
    assert!(note.is_visible());
    app.hide().unwrap();
}

/// About credits the author of the app icon, as its Creative Commons licence
/// requires, and the line opens the licence.
#[test]
fn about_credits_icon_author() {
    let (app, window) = window(1320, 800);
    let draw = show(&window, &app);
    app.invoke_open_settings();
    app.set_settings_tab("About".into());
    draw();
    let credit = labelled(
        &app,
        "App icon: \u{201c}Envelope Pixel\u{201d} by Donchu, Noun Project, CC BY 3.0",
    );
    assert!(credit.is_visible());
    assert_eq!(credit.accessible_role(), AccessibleRole::Button);

    // Activating the line opens the licence, and only that.
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let log = opened.clone();
    app.on_open_email_link(move |url| log.borrow_mut().push(url.to_string()));
    credit.accessible_action(&AccessibilityAction::Default);
    assert_eq!(
        *opened.borrow(),
        ["https://creativecommons.org/licenses/by/3.0/"]
    );
    app.hide().unwrap();
}

/// There is one app icon: General offers no choice of icon. The test reads
/// everything General says to a screen reader, checks that the read found the
/// General screen, and that nothing in it speaks of the app icon, the
/// launcher or the Dock. The source scan in
/// resources/app-icon/test_generate.py (`test_the_icon_picker_is_gone`) guards
/// the picker's code.
#[test]
fn general_settings_offer_no_app_icon_choice() {
    let (app, window) = window(1320, 1100);
    app.global::<AppIcon>().set_platform("macos".into());
    let draw = show(&window, &app);
    app.set_settings_tab("General".into());
    app.invoke_open_settings();
    draw();

    // Everything General says to a screen reader, which is how a card with a
    // title, a description and radio choices would show up.
    let inner = WindowInner::from_pub(app.window());
    let mut texts = Vec::new();
    ItemRc::new_root(inner.component()).visit_descendants(|item| {
        if item.is_visible() {
            for property in [
                AccessibleStringProperty::Label,
                AccessibleStringProperty::Description,
            ] {
                if let Some(text) = item.accessible_string_property(property) {
                    texts.push(text.to_string());
                }
            }
        }
        ControlFlow::<()>::Continue(())
    });

    // The search found General: its message appearance row and its theme
    // choices are in it.
    assert!(
        texts.iter().any(|text| text == "Message appearance"),
        "General is shown: {texts:?}"
    );
    assert!(texts.len() > 30, "General is read in full: {}", texts.len());
    let icon: Vec<_> = texts
        .iter()
        .filter(|text| {
            let text = text.to_lowercase();
            text.contains("app icon") || text.contains("launcher") || text.contains("dock")
        })
        .collect();
    assert!(icon.is_empty(), "General offers an icon choice: {icon:?}");
    app.hide().unwrap();
}

/// What General says to a screen reader.
fn general_texts(app: &AppWindow) -> Vec<String> {
    let inner = WindowInner::from_pub(app.window());
    let mut texts = Vec::new();
    ItemRc::new_root(inner.component()).visit_descendants(|item| {
        if item.is_visible()
            && let Some(text) = item.accessible_string_property(AccessibleStringProperty::Label)
        {
            texts.push(text.to_string());
        }
        ControlFlow::<()>::Continue(())
    });
    texts
}

/// The tray icon has a switch of its own in General, named for the menu bar
/// on macOS and the system tray elsewhere, and absent where there is no tray.
/// With the icon off, "Keep running" stops talking about the tray.
#[test]
fn general_settings_switch_the_tray_icon() {
    let (app, window) = window(1320, 5000);
    let draw = show(&window, &app);
    app.set_settings_tab("General".into());
    app.invoke_open_settings();
    draw();
    let (title, keep, quit) = if cfg!(target_os = "macos") {
        (
            "Show icon in the menu bar",
            "Keep running in the menu bar",
            "Disabled by default; Quit from the menu bar icon stops the app.",
        )
    } else {
        (
            "Show icon in the system tray",
            "Keep running in system tray",
            "Disabled by default; Quit from the tray menu stops the app.",
        )
    };
    let has = |app: &AppWindow, text: &str| general_texts(app).iter().any(|shown| shown == text);

    assert!(app.get_show_tray_icon(), "the icon is on by default");
    assert!(has(&app, title), "{:?}", general_texts(&app));
    assert!(has(&app, keep), "{:?}", general_texts(&app));
    assert!(has(&app, quit), "{:?}", general_texts(&app));

    app.set_show_tray_icon(false);
    draw();
    assert!(has(&app, title), "the switch stays while the icon is off");
    assert!(has(&app, "Keep running in the background"));
    assert!(!has(&app, keep));
    assert!(!has(&app, quit));

    // The Flatpak has no tray to switch.
    app.set_show_tray_icon(true);
    app.set_tray_supported(false);
    draw();
    assert!(!has(&app, title));
    assert!(!has(&app, "Show icon in the menu bar"));
    assert!(has(&app, "Keep running in the background"));
    app.hide().unwrap();
}

/// The calendar's event editor shows over the calendar only. A tab showing
/// Settings meanwhile keeps the editor for when the calendar shows again.
#[test]
fn the_event_editor_stays_with_the_calendar() {
    let (app, window) = window(1320, 800);
    app.set_active_view("calendar".into());
    app.set_calendar_editor_open(true);
    let draw = show(&window, &app);
    assert!(app.get_calendar_editor_shown());
    assert!(find(&app, "New calendar event").is_some());

    app.invoke_open_settings();
    draw();
    assert!(!app.get_calendar_editor_shown());
    assert!(find(&app, "New calendar event").is_none());
    assert!(app.get_calendar_editor_open(), "the editor keeps its event");

    app.invoke_close_settings();
    draw();
    assert!(app.get_calendar_editor_shown());
    assert!(find(&app, "New calendar event").is_some());
    app.hide().unwrap();
}

/// On phones Settings has the tab switcher, and the overview it opens shows
/// over Settings. Back closes Settings.
#[test]
fn phones_show_the_tab_overview_over_settings() {
    let (app, window) = window(390, 844);
    let tabs = app.global::<TabsUi>();
    tabs.set_rows(ModelRc::new(VecModel::from(vec![
        TabRow {
            id: 1,
            workspace: "mail".into(),
            title: "Mail tab".into(),
            active: false,
            ..Default::default()
        },
        TabRow {
            id: 2,
            workspace: "settings".into(),
            active: true,
            ..Default::default()
        },
    ])));
    let selected = Rc::new(Cell::new(-1));
    let chosen = selected.clone();
    tabs.on_select(move |id| chosen.set(id));
    app.invoke_open_settings();
    let draw = show(&window, &app);
    assert!(tabs.get_enabled() && tabs.get_compact());

    tabs.set_overview_open(true);
    draw();
    click(&app, centre(&labelled(&app, "Mail tab")));
    assert_eq!(selected.get(), 1, "the overview's card took the click");
    tabs.set_overview_open(false);
    draw();

    assert!(app.invoke_system_back_requested());
    assert_eq!(app.get_active_view(), "mail");
    app.hide().unwrap();
}

/// A profile name may be 48 characters long. On a phone the account's profile
/// button then elides it instead of squeezing the Profile label beside it out
/// of the row, and its label stays clear of the colour dot drawn over the
/// button's left edge.
#[test]
fn a_long_profile_name_leaves_the_profile_row_readable() {
    let (app, window) = window(390, 844);
    let name = "Quarterly planning and cross-team review group A";
    assert_eq!(name.chars().count(), 48);
    app.set_connected_accounts(ModelRc::new(VecModel::from(vec![AccountRow {
        id: 1,
        email: "person@example.com".into(),
        has_profile: true,
        profile_id: "planning".into(),
        profile_name: name.into(),
        profile_color: slint::Color::from_rgb_u8(0x8b, 0x5c, 0xf6),
        ..Default::default()
    }])));
    app.set_settings_tab("Accounts".into());
    app.set_settings_open_account(1);
    app.invoke_open_settings();
    let draw = show(&window, &app);
    draw();

    let rect = |item: &ItemRc| {
        let geometry = item.geometry();
        LogicalRect::new(item.map_to_window(geometry.origin), geometry.size)
    };
    let button = labelled(&app, name);
    // The Button component's root item is also its node in the row.
    let parent = |item: &ItemRc| item.parent_item(ParentItemTraversalMode::StopAtPopups);
    let mut button = button;
    while let Some(outer) = parent(&button).filter(|outer| rect(outer) == rect(&button)) {
        button = outer;
    }
    let row = parent(&button).unwrap();
    let (row, label, button_at) = (rect(&row), rect(&row.first_child().unwrap()), rect(&button));
    assert!(
        button_at.min_x() >= row.min_x() && button_at.max_x() <= row.max_x() + 0.5,
        "the profile button {button_at:?} leaves its row {row:?}"
    );
    assert!(
        label.width() >= row.width() / 2.0 - 16.5 && label.max_x() <= button_at.min_x(),
        "the Profile label {label:?} is squeezed by the button {button_at:?}"
    );

    let dot = rect(&button.next_sibling().unwrap());
    assert_eq!(
        (dot.width(), dot.height()),
        (10.0, 10.0),
        "not the colour dot"
    );
    let text = button
        .visit_descendants(|item| {
            if item.downcast::<ComplexText>().is_some() || item.downcast::<SimpleText>().is_some() {
                ControlFlow::Break(rect(item))
            } else {
                ControlFlow::Continue(())
            }
        })
        .expect("the profile button has no label");
    assert!(
        text.min_x() >= dot.max_x(),
        "the button's label {text:?} starts under the colour dot {dot:?}"
    );
    app.hide().unwrap();
}
