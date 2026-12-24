//! Settings → AI agents and the window that asks about an attachment. With
//! RMAIL_RENDER_DIR set, their pictures are written there too, as PPM.

use i_slint_core::accessibility::{AccessibilityAction, AccessibleStringProperty};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::window::WindowInner;
use rmail::{
    AccountRow, AgentAccess, AgentAccount, AgentActivityEntry, AgentQuestionWindow, AppWindow,
    MotionSettings,
};
use slint::platform::{
    Key, Platform, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use slint::{ComponentHandle, ModelRc, PhysicalSize, Rgb8Pixel, VecModel};
use std::{cell::RefCell, ops::ControlFlow, rc::Rc};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn platform() -> Rc<MinimalSoftwareWindow> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    window
}

/// Draws the window, and writes the picture when asked to.
fn draw(window: &Rc<MinimalSoftwareWindow>, name: &str) {
    let size = window.size();
    let (width, height) = (size.width as usize, size.height as usize);
    let mut pixels = vec![Rgb8Pixel::default(); width * height];
    // Twice, with time for a color that changes with the theme to settle.
    for pause in [0, 250] {
        std::thread::sleep(std::time::Duration::from_millis(pause));
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width);
        });
    }
    if let Some(directory) = std::env::var_os("RMAIL_RENDER_DIR") {
        let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
        file.extend(pixels.iter().flat_map(|pixel| [pixel.r, pixel.g, pixel.b]));
        std::fs::write(
            std::path::Path::new(&directory).join(format!("{name}.ppm")),
            file,
        )
        .unwrap();
    }
}

fn find(window: &slint::Window, label: &str) -> Option<ItemRc> {
    ItemRc::new_root(WindowInner::from_pub(window).component()).visit_descendants(|item| {
        if item
            .accessible_string_property(AccessibleStringProperty::Label)
            .is_some_and(|text| text.as_str() == label)
        {
            ControlFlow::Break(item.clone())
        } else {
            ControlFlow::Continue(())
        }
    })
}

fn press(window: &slint::Window, label: &str) {
    find(window, label)
        .unwrap_or_else(|| panic!("nothing is labelled {label:?}"))
        .accessible_action(&AccessibilityAction::Default);
}

fn account(id: i32, name: &str, address: &str) -> AgentAccount {
    AgentAccount {
        id,
        name: name.into(),
        address: address.into(),
        allowed: false,
        writable: !address.is_empty(),
        can_write_drafts: false,
        can_send: false,
        can_mark: false,
        can_move: false,
        can_label: false,
        folders_summary: "All folders".into(),
        folders_open: false,
        folders: ModelRc::default(),
    }
}

#[test]
fn every_account_has_switches_of_its_own() {
    let window = platform();
    let app = AppWindow::new().unwrap();
    let access = app.global::<AgentAccess>();
    access.set_available(true);
    access.set_enabled(true);
    access.set_accounts(ModelRc::new(VecModel::from(vec![
        AgentAccount {
            allowed: true,
            can_write_drafts: true,
            can_send: true,
            can_mark: true,
            ..account(1, "Work", "sam@work.example")
        },
        AgentAccount {
            allowed: true,
            ..account(2, "Home", "sam@home.example")
        },
        account(3, "Club", "sam@club.example"),
        AgentAccount {
            allowed: true,
            ..account(4, "Mail on this device", "")
        },
    ])));
    access.set_can_read_calendar(true);
    access.set_activity(ModelRc::new(VecModel::from(vec![AgentActivityEntry {
        id: 1,
        undoable: false,
        undone: false,
        time: "12:40".into(),
        agent: "Desktop assistant".into(),
        action: "Asked for an attachment".into(),
        detail: "Work · Not allowed".into(),
        refused: true,
        failed: false,
    }])));
    let changes = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&changes);
    access.on_set_right(move |account, right, allowed| {
        seen.borrow_mut()
            .push((account, right.to_string(), allowed));
    });
    let quits = Rc::new(RefCell::new(0));
    let seen = Rc::clone(&quits);
    access.on_quit_completely(move || *seen.borrow_mut() += 1);

    app.global::<MotionSettings>().set_enabled(false);
    app.set_startup_ready(true);
    app.set_startup_hydrated(true);
    // Without an account the first-run screen covers everything.
    app.set_connected_accounts(ModelRc::new(VecModel::from(vec![AccountRow {
        id: 1,
        email: "sam@work.example".into(),
        ..Default::default()
    }])));
    app.set_settings_tab("Agents".into());
    app.set_active_view("settings".into());
    app.show().unwrap();
    for (size, width, height) in [("desktop", 1180, 2300), ("phone", 390, 2900)] {
        window.set_size(PhysicalSize::new(width, height));
        for theme in ["light", "dark"] {
            app.set_theme_mode(theme.into());
            draw(&window, &format!("settings-{size}-{theme}"));
        }
    }

    window.set_size(PhysicalSize::new(1180, 2300));
    draw(&window, "settings-last");
    let app_window = app.window();
    press(app_window, "Send mail, Work");
    press(app_window, "Move messages, Home");
    press(app_window, "Allow agents: sam@club.example");
    assert_eq!(
        *changes.borrow(),
        [
            (1, "send".to_owned(), false),
            (2, "move".to_owned(), true),
            (3, "read".to_owned(), true),
        ]
    );
    // A closed account shows no rights, and mail kept here can't be sent.
    assert!(find(app_window, "Mark messages, Club").is_none());
    assert!(find(app_window, "Mark messages, Mail on this device").is_some());
    assert!(find(app_window, "Send mail, Mail on this device").is_none());
    press(app_window, "Quit rmail completely");
    assert_eq!(*quits.borrow(), 1);
}

#[test]
fn the_question_says_no_unless_the_user_picks_yes() {
    let window = platform();
    let question = AgentQuestionWindow::new().unwrap();
    question.set_agent("Desktop assistant".into());
    question.set_file("Quarterly report.pdf".into());
    question.set_size("1.4 MB".into());
    question.set_sender("Priya Shah <priya@work.example>".into());
    question.set_subject("Numbers for Thursday".into());
    question.set_account("sam@work.example".into());
    question.set_destination(
        "/Users/sam/Library/Application Support/Some assistant/workspace/2026/december/inbox/Quarterly report.pdf"
            .into(),
    );
    let answers = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&answers);
    question.on_answered(move |allowed| seen.borrow_mut().push(allowed));
    question.show().unwrap();
    let key = |key: Key| {
        for event in [
            WindowEvent::KeyPressed { text: key.into() },
            WindowEvent::KeyReleased { text: key.into() },
        ] {
            question.window().dispatch_event(event);
        }
    };

    // Allow does nothing at first, and Return is a no.
    window.set_size(PhysicalSize::new(480, 470));
    draw(&window, "question-not-ready");
    press(question.window(), "Allow");
    assert!(answers.borrow().is_empty());
    key(Key::Return);
    key(Key::Escape);
    assert_eq!(
        answers.borrow_mut().drain(..).collect::<Vec<_>>(),
        [false, false]
    );

    question.set_ready(true);
    for (size, width, height) in [("desktop", 480, 470), ("phone", 390, 844)] {
        window.set_size(PhysicalSize::new(width, height));
        for theme in ["light", "dark"] {
            question.set_theme(theme.into());
            draw(&window, &format!("question-{size}-{theme}"));
        }
    }
    key(Key::Return);
    press(question.window(), "Allow");
    assert_eq!(*answers.borrow(), [false, true]);

    // The same window asks before files go out, and names each.
    let texts = |texts: &[&str]| {
        let texts = texts.iter().map(|text| (*text).into()).collect::<Vec<_>>();
        ModelRc::new(VecModel::<slint::SharedString>::from(texts))
    };
    question.set_sending(true);
    question.set_files(texts(&["Budget 2027.xlsx (84 KB)", "Notes.txt (2 KB)"]));
    question.set_recipients(texts(&["Alex Morgan <alex@example.com>"]));
    for (size, width, height) in [("desktop", 480, 470), ("phone", 390, 844)] {
        window.set_size(PhysicalSize::new(width, height));
        for theme in ["light", "dark"] {
            question.set_theme(theme.into());
            draw(&window, &format!("sending-{size}-{theme}"));
        }
    }
    for fact in [
        "File: Budget 2027.xlsx (84 KB)",
        "File: Notes.txt (2 KB)",
        "Goes to: Alex Morgan <alex@example.com>",
    ] {
        assert!(find(question.window(), fact).is_some(), "{fact}");
    }
    assert!(find(question.window(), "File: Quarterly report.pdf (1.4 MB)").is_none());

    let scroll = "Scroll to see everyone it goes to and every file.";
    assert!(find(question.window(), scroll).is_none(), "all of it fits");

    // However many files there are, who gets them is in sight, and the window
    // says there is more to see.
    let files = (1..=32)
        .map(|n| format!("Report {n}.pdf (1 KB)"))
        .collect::<Vec<_>>();
    question.set_files(texts(&files.iter().map(String::as_str).collect::<Vec<_>>()));
    question.set_recipients(texts(&["alex@example.com", "eve@example.com"]));
    window.set_size(PhysicalSize::new(480, 470));
    draw(&window, "sending-many");
    let place = |label: &str| {
        let item = find(question.window(), label).unwrap();
        let area = item.geometry();
        item.map_to_window(area.origin).y + area.height()
    };
    let more = place(scroll);
    assert!(place("Goes to: eve@example.com") < more);
    assert!(place("File: Report 32.pdf (1 KB)") > more);
}
