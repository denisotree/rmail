//! The mail account form shows what it will submit: values reset or filled in
//! after the user typed reach the fields, and closing Settings closes the form.

use i_slint_core::accessibility::{
    AccessibilityAction, AccessibleStringProperty, SupportedAccessibilityAction,
};
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::Clip;
use i_slint_core::window::WindowInner;
use rmail::AppWindow;
use slint::ComponentHandle;
use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{cell::RefCell, ops::ControlFlow, rc::Rc};

slint::slint! {
    #[edition = "1.19"]
    import { SettingsDialog } from "../ui/dialogs/settings-dialog.slint";
    import { OnboardingView } from "../ui/views/onboarding-view.slint";

    export component GoogleOnboardingHarness inherits Window {
        preferred-width: 1000px;
        preferred-height: 900px;
        in-out property <bool> google;

        OnboardingView {
            width: parent.width;
            height: parent.height;
            startup-ready: true;
            google-available: root.google;
        }
    }

    export component GoogleSettingsHarness inherits Window {
        preferred-width: 1320px;
        preferred-height: 800px;
        in-out property <bool> google;
        in property <bool> compact;

        SettingsDialog {
            width: parent.width;
            height: parent.height;
            settings_tab: "Accounts";
            account_form_open: false;
            compact: root.compact;
            google_oauth_available: root.google;
        }
    }

    export component AccountFormHarness inherits Window {
        preferred-width: 1320px;
        preferred-height: 800px;
        in-out property <bool> form-open: true;
        in-out property <string> email;
        in-out property <string> password;
        callback connect(string, string, string);

        SettingsDialog {
            width: parent.width;
            height: parent.height;
            settings_tab: "Accounts";
            account_form_open <=> root.form-open;
            account_email <=> root.email;
            account_password <=> root.password;
            account_protocol: "jmap";
            add_password_account(protocol, email, username, password, jmap-url, incoming-host, incoming-port, smtp-host, smtp-port) => {
                root.connect(protocol, email, password);
            }
        }
    }

    export component ImapFormHarness inherits Window {
        preferred-width: 1320px;
        preferred-height: 800px;
        in-out property <bool> sends-mail: true;
        callback connect(string, string);

        SettingsDialog {
            width: parent.width;
            height: parent.height;
            settings_tab: "Accounts";
            account_form_open: true;
            account_email: "me@example.com";
            account_password: "secret";
            account_protocol: "imap";
            incoming_host: "imap.example.com";
            account_sends_mail <=> root.sends-mail;
            add_password_account(protocol, email, username, password, jmap-url, incoming-host, incoming-port, smtp-host, smtp-port) => {
                root.connect(smtp-host, smtp-port);
            }
        }
    }
}

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

/// The shown element whose accessible `property` is `value`.
fn shown(window: &slint::Window, property: AccessibleStringProperty, value: &str) -> ItemRc {
    let inner = WindowInner::from_pub(window);
    ItemRc::new_root(inner.component())
        .visit_descendants(|item| {
            if item.is_visible()
                && item.accessible_string_property(property).as_deref() == Some(value)
            {
                ControlFlow::Break(item.clone())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap_or_else(|| panic!("no shown element with {value:?}"))
}

/// The shown text input whose placeholder reads `placeholder`. The
/// placeholder is its own element, just ahead of the input in the tree.
fn field(ui: &AccountFormHarness, placeholder: &str) -> ItemRc {
    let inner = WindowInner::from_pub(ui.window());
    let mut after_placeholder = false;
    ItemRc::new_root(inner.component())
        .visit_descendants(|item| {
            let label = item.accessible_string_property(AccessibleStringProperty::Label);
            if label.as_deref() == Some(placeholder) {
                after_placeholder = true;
            } else if after_placeholder
                && item
                    .accessible_string_property(AccessibleStringProperty::Value)
                    .is_some()
            {
                if item.is_visible() {
                    return ControlFlow::Break(item.clone());
                }
                after_placeholder = false;
            }
            ControlFlow::Continue(())
        })
        .unwrap_or_else(|| panic!("no shown field with placeholder {placeholder:?}"))
}

/// Replaces the field's text the way typing does.
fn type_into(ui: &AccountFormHarness, placeholder: &str, text: &str) {
    field(ui, placeholder).accessible_action(&AccessibilityAction::SetValue(text.into()));
}

fn shows(ui: &AccountFormHarness, placeholder: &str) -> String {
    field(ui, placeholder)
        .accessible_string_property(AccessibleStringProperty::Value)
        .unwrap_or_default()
        .to_string()
}

fn press_connect(ui: &AccountFormHarness) {
    shown(
        ui.window(),
        AccessibleStringProperty::Label,
        "Connect account",
    )
    .accessible_action(&AccessibilityAction::Default);
}

/// Whether nothing hides `item` with `visible: false`. Scrolling the form
/// brings it into view, so lying past the scroll view's edge doesn't count.
fn reachable(item: &ItemRc) -> bool {
    let mut current = Some(item.clone());
    while let Some(ancestor) = current {
        if let Some(clip) = ancestor.downcast::<Clip>() {
            let clip = clip.as_pin_ref();
            if clip.is_visibility_clip() && clip.clip() {
                return false;
            }
        }
        current = ancestor.parent_item(ParentItemTraversalMode::StopAtPopups);
    }
    true
}

/// Activates the reachable control labelled `label`, as assistive
/// technology does, passing over texts with the same words.
fn press(window: &slint::Window, label: &str) {
    let inner = WindowInner::from_pub(window);
    ItemRc::new_root(inner.component())
        .visit_descendants(|item| {
            if reachable(item)
                && item
                    .supported_accessibility_actions()
                    .contains(SupportedAccessibilityAction::Default)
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
        .unwrap_or_else(|| panic!("no reachable control labelled {label:?}"))
        .accessible_action(&AccessibilityAction::Default);
}

/// Whether any reachable element reads `label`.
fn shows_label(window: &slint::Window, label: &str) -> bool {
    let inner = WindowInner::from_pub(window);
    ItemRc::new_root(inner.component())
        .visit_descendants(|item| {
            if reachable(item)
                && item
                    .accessible_string_property(AccessibleStringProperty::Label)
                    .as_deref()
                    == Some(label)
            {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .is_some()
}

const EMAIL: &str = "name@example.com";
const PASSWORD: &str = "Stored securely in your system keyring";

#[test]
fn account_form_fields_follow_their_values() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = AccountFormHarness::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1320, 800));
    ui.show().unwrap();
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let recorded = submitted.clone();
    ui.on_connect(move |protocol, email, password| {
        recorded.borrow_mut().push((
            protocol.to_string(),
            email.to_string(),
            password.to_string(),
        ));
    });

    type_into(&ui, EMAIL, "first@example.com");
    type_into(&ui, PASSWORD, "first-secret");
    assert_eq!(ui.get_email(), "first@example.com");
    assert_eq!(ui.get_password(), "first-secret");

    // A connected account clears the form, and opening it again starts
    // empty: fields the user typed in must show that too.
    ui.set_email("".into());
    ui.set_password("".into());
    assert_eq!(shows(&ui, EMAIL), "");
    assert_eq!(shows(&ui, PASSWORD), "");

    // With nothing shown, Connect stays off, as the form looks.
    type_into(&ui, EMAIL, "second@example.com");
    press_connect(&ui);
    assert!(submitted.borrow().is_empty());

    // Filled in again, it connects with exactly what is shown.
    type_into(&ui, PASSWORD, "second-secret");
    press_connect(&ui);
    assert_eq!(
        submitted.borrow().as_slice(),
        [(
            "jmap".to_owned(),
            "second@example.com".to_owned(),
            "second-secret".to_owned()
        )]
    );

    // Editing an account fills the form in, also over typed text.
    ui.set_email("admin@example.com".into());
    assert_eq!(shows(&ui, EMAIL), "admin@example.com");
    ui.hide().unwrap();

    // Hiding Settings destroys its dialog before the dialog's own handlers
    // run, so the window closes the forms and forgets typed passwords.
    let app = AppWindow::new().unwrap();
    app.show().unwrap();
    app.invoke_open_settings();
    slint::platform::update_timers_and_animations();
    app.set_account_form_open(true);
    app.set_account_password("typed".into());
    app.set_smtp_password("relay".into());
    app.set_caldav_account_id(3);
    app.set_caldav_connection_id(5);
    app.set_caldav_password("calendar".into());
    app.set_carddav_account_id(4);
    app.set_carddav_password("contacts".into());
    app.set_carddav_manage_existing(true);
    app.invoke_close_settings();
    slint::platform::update_timers_and_animations();
    assert!(!app.get_account_form_open());
    assert_eq!(app.get_account_password(), "");
    assert_eq!(app.get_smtp_password(), "");
    assert_eq!(app.get_caldav_account_id(), -1);
    assert_eq!(app.get_caldav_connection_id(), -1);
    assert_eq!(app.get_caldav_password(), "");
    assert_eq!(app.get_carddav_account_id(), -1);
    assert_eq!(app.get_carddav_password(), "");
    assert!(!app.get_carddav_manage_existing());
}

/// An account that only receives mail needs no SMTP server, and connects
/// without one (#252).
#[test]
fn an_account_that_only_receives_needs_no_smtp_server() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = ImapFormHarness::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1320, 800));
    ui.show().unwrap();
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let recorded = submitted.clone();
    ui.on_connect(move |host, port| {
        recorded
            .borrow_mut()
            .push((host.to_string(), port.to_string()));
    });

    // Sending needs an SMTP server first.
    assert!(shows_label(ui.window(), "smtp.example.com"));
    press(ui.window(), "Connect account");
    assert!(submitted.borrow().is_empty());

    press(ui.window(), "Advanced settings");
    slint::platform::update_timers_and_animations();
    press(ui.window(), "Send mail");
    assert!(!ui.get_sends_mail());
    assert!(!shows_label(ui.window(), "smtp.example.com"));
    assert!(!shows_label(ui.window(), "SMTP sign-in"));
    press(ui.window(), "Connect account");
    assert_eq!(submitted.borrow().len(), 1);
}

const GOOGLE_BUTTON: &str = "Sign in with Google";
const NO_GOOGLE_HINT_ONBOARDING: &str = "This build has no Google sign-in. Use an app password with Connect another provider, or add your own app keys in Sign-in settings.";
const NO_GOOGLE_HINT_SETTINGS: &str = "This build has no Google sign-in. Use an app password with Add mail account, or add your own app keys in Sign-in settings.";
const UNVERIFIED_NOTE: &str =
    "Google may say it hasn't verified rmail. Choose Advanced, then Go to rmail-client.";

/// Whether the shown Google button is enabled.
fn google_enabled(window: &slint::Window) -> bool {
    shown(window, AccessibleStringProperty::Label, GOOGLE_BUTTON)
        .accessible_string_property(AccessibleStringProperty::Enabled)
        .as_deref()
        != Some("false")
}

/// What a screen reader says about the shown Google button after its label.
fn google_description(window: &slint::Window) -> String {
    shown(window, AccessibleStringProperty::Label, GOOGLE_BUTTON)
        .accessible_string_property(AccessibleStringProperty::Description)
        .unwrap_or_default()
        .to_string()
}

/// The Google button is only on when the build has keys; without them a
/// sentence says what to do instead, with them one warns about Google's
/// "not verified" screen.
fn assert_google_follows(window: &slint::Window, hint: &str, set_available: impl Fn(bool)) {
    set_available(false);
    slint::platform::update_timers_and_animations();
    assert!(!google_enabled(window));
    assert_eq!(google_description(window), hint);
    assert!(shows_label(window, hint));
    assert!(!shows_label(window, UNVERIFIED_NOTE));

    set_available(true);
    slint::platform::update_timers_and_animations();
    assert!(google_enabled(window));
    assert_eq!(google_description(window), UNVERIFIED_NOTE);
    assert!(shows_label(window, UNVERIFIED_NOTE));
    assert!(!shows_label(window, hint));
}

#[test]
fn google_button_follows_availability() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let onboarding = GoogleOnboardingHarness::new().unwrap();
    onboarding
        .window()
        .set_size(slint::PhysicalSize::new(1000, 900));
    onboarding.show().unwrap();
    assert_google_follows(onboarding.window(), NO_GOOGLE_HINT_ONBOARDING, |on| {
        onboarding.set_google(on)
    });
    // A phone is narrower: the same texts, in the same state.
    onboarding
        .window()
        .set_size(slint::PhysicalSize::new(400, 800));
    assert_google_follows(onboarding.window(), NO_GOOGLE_HINT_ONBOARDING, |on| {
        onboarding.set_google(on)
    });
    onboarding.hide().unwrap();

    let settings = GoogleSettingsHarness::new().unwrap();
    settings
        .window()
        .set_size(slint::PhysicalSize::new(1320, 800));
    settings.show().unwrap();
    assert_google_follows(settings.window(), NO_GOOGLE_HINT_SETTINGS, |on| {
        settings.set_google(on)
    });
    settings.hide().unwrap();

    // The compact layout has its own buttons and its own enabled condition.
    let phone = GoogleSettingsHarness::new().unwrap();
    phone.set_compact(true);
    phone.window().set_size(slint::PhysicalSize::new(400, 800));
    phone.show().unwrap();
    assert_google_follows(phone.window(), NO_GOOGLE_HINT_SETTINGS, |on| {
        phone.set_google(on)
    });
}
