//! Native window and system-tray lifecycle wiring.
//!
//! Window close behavior, tray actions, background resource release, and
//! persistence of the close-to-tray, sign-in and window-frame preferences form
//! one lifecycle boundary. Keeping that boundary here makes the application
//! composition root independent of platform window policy.

use super::*;

#[cfg(target_os = "macos")]
mod macos;

/// How long the window must stay minimized before its rendering buffers are
/// released. Shorter interruptions keep the rendered message ready.
#[cfg(desktop)]
const MINIMIZED_RELEASE_DELAY: Duration = Duration::from_secs(10);
/// Let Slint destroy the native surface and process pending property changes
/// that may still own image references before returning memory.
pub(super) const TRIM_DELAY: Duration = Duration::from_millis(250);
/// Coalesces the burst of startup updates applied while the window is hidden.
const HIDDEN_TRIM_DELAY: Duration = Duration::from_secs(1);

/// How long macOS takes to hide the app's windows.
#[cfg(target_os = "macos")]
const UNVEIL_DELAY: Duration = Duration::from_millis(400);

thread_local! {
    static LIFECYCLE: Lifecycle = Lifecycle::default();
}

#[derive(Default)]
struct Lifecycle {
    minimized_release: Timer,
    hidden_trim: Timer,
    /// The last minimized state reported by the platform.
    minimized: Cell<bool>,
    /// Rendering was suspended because the window stayed minimized.
    released_while_minimized: Cell<bool>,
    /// Deferred until the window is first shown after a background start.
    first_show: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// Maximized and full-screen state when the window was hidden.
    hidden_state: Cell<(bool, bool)>,
    /// The main window was closed while messages were being written in
    /// their own windows; the application ends when the last one closes.
    quit_after_composers: Cell<bool>,
    /// How many times the app asked to end.
    quits_requested: Cell<u32>,
    /// The main window, for the Dock icon to follow.
    window: RefCell<Option<slint::Weak<AppWindow>>>,
    /// Whether the Dock last had the app, once that was settled.
    in_dock: Cell<Option<bool>>,
    /// The desktop has a place that shows the tray icon.
    #[cfg(desktop)]
    icon_seen: Cell<bool>,
    /// How many times each switch was toggled.
    tray_icon_toggles: Cell<u64>,
    close_toggles: Cell<u64>,
}

pub(super) fn create_and_register_window_lifecycle(
    app: &AppWindow,
    runtime: &tokio::runtime::Handle,
) -> Result<(), slint::PlatformError> {
    #[cfg(mobile)]
    app.set_close_to_tray(false);
    LIFECYCLE.with(|lifecycle| *lifecycle.window.borrow_mut() = Some(app.as_weak()));
    follow_windows_in_dock();
    // Phones, tablets and the Flatpak have no tray icon: on the Flatpak
    // closing keeps it running in the background, and Settings says so.
    app.set_tray_supported(tray_available(cfg!(mobile), cfg!(feature = "flatpak")));

    // Opening the running app from the Dock or Finder shows its window.
    #[cfg(target_os = "macos")]
    {
        let app = app.as_weak();
        let app_for_quit = app.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            macos::on_reopen(move || {
                if let Some(app) = app.upgrade() {
                    activate(&app, None);
                }
            });
            let app = app_for_quit;
            let hooked = macos::on_quit(move |from| {
                let Some(app) = app.upgrade() else {
                    return true;
                };
                let stays = stays_after_quit(from, stays_for_agents());
                if stays {
                    hide_for_agents(&app);
                }
                !stays
            });
            if !hooked {
                eprintln!("quitting will end rmail even while AI agents may connect");
            }
        });
    }

    let app_for_close = app.as_weak();
    #[cfg(feature = "flatpak")]
    let runtime = runtime.clone();
    app.window().on_close_requested(move || {
        let Some(app) = app_for_close.upgrade() else {
            return slint::CloseRequestResponse::HideWindow;
        };
        if app.invoke_system_back_requested() {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        if app.get_close_to_tray() || stays_for_agents() {
            prepare_for_tray(&app);
            #[cfg(feature = "flatpak")]
            describe_background(&app, &runtime);
            if stays_for_agents() {
                say_it_stays(&app);
            }
            slint::CloseRequestResponse::HideWindow
        } else if composer::open_windows() > 0 {
            LIFECYCLE.with(|lifecycle| lifecycle.quit_after_composers.set(true));
            prepare_for_tray(&app);
            slint::CloseRequestResponse::HideWindow
        } else {
            end_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });

    #[cfg(not(feature = "flatpak"))]
    let _ = runtime;
    Ok(())
}

/// Whether there is a tray icon to show: not on phones and tablets, and not
/// in the Flatpak.
fn tray_available(mobile: bool, flatpak: bool) -> bool {
    !mobile && !flatpak
}

/// The two switches whose failed saves are put back.
#[derive(Clone, Copy)]
enum Toggle {
    TrayIcon,
    CloseToTray,
}

/// A switch whose save failed: the value it had been switched to, and which
/// toggle of that switch that was.
#[derive(Clone, Copy, Debug)]
pub(super) struct ToggleFailure {
    failed: bool,
    generation: u64,
}

impl ToggleFailure {
    fn new(failed: bool, generation: u64) -> Self {
        Self { failed, generation }
    }
}

/// Count a toggle of `toggle`, and say which one it is. Saves finish in any
/// order, so a failure only counts while no later toggle has happened.
fn begin_toggle(toggle: Toggle) -> u64 {
    LIFECYCLE.with(|lifecycle| {
        let counter = match toggle {
            Toggle::TrayIcon => &lifecycle.tray_icon_toggles,
            Toggle::CloseToTray => &lifecycle.close_toggles,
        };
        counter.set(counter.get() + 1);
        counter.get()
    })
}

/// The latest toggle of `toggle`.
fn latest_toggle(toggle: Toggle) -> u64 {
    LIFECYCLE.with(|lifecycle| match toggle {
        Toggle::TrayIcon => lifecycle.tray_icon_toggles.get(),
        Toggle::CloseToTray => lifecycle.close_toggles.get(),
    })
}

/// What to put back for a setting that was switched to `failed` by toggle
/// `generation` and could not be saved: the other value, unless the setting
/// was toggled again meanwhile (`latest` is a later one) or changed in some
/// other way (`current` is no longer `failed`), when the later choice wins.
fn restored(current: bool, failed: bool, generation: u64, latest: u64) -> Option<bool> {
    (generation == latest && current == failed).then_some(!failed)
}

/// Put back the tray icon and the background setting whose saves failed,
/// unless they were changed since.
pub(super) fn revert_failed_toggles(
    app: &AppWindow,
    runtime: &tokio::runtime::Handle,
    tray_icon: Option<ToggleFailure>,
    close_to_tray: Option<ToggleFailure>,
) {
    if let Some(back) = tray_icon.and_then(|toggle| {
        restored(
            app.get_show_tray_icon(),
            toggle.failed,
            toggle.generation,
            latest_toggle(Toggle::TrayIcon),
        )
    }) {
        app.set_show_tray_icon(back);
        show_icon(app, runtime);
    }
    if let Some(back) = close_to_tray.and_then(|toggle| {
        restored(
            app.get_close_to_tray(),
            toggle.failed,
            toggle.generation,
            latest_toggle(Toggle::CloseToTray),
        )
    }) {
        app.set_close_to_tray(back);
    }
}

/// Who asks the app to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuitFrom {
    /// Command-Q, the app menu or the Dock on macOS, Control+Q on Linux.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    User,
    /// The user logs out, or the computer restarts or shuts down.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Session,
}

/// Whether quitting only hides the app: while AI agents may connect, unless
/// the whole session ends, which nothing here may hold up.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn stays_after_quit(from: QuitFrom, agents: bool) -> bool {
    agents && from == QuitFrom::User
}

/// Whether AI agents may connect, so closing or quitting leaves rmail in the
/// background.
fn stays_for_agents() -> bool {
    #[cfg(all(test, desktop))]
    if tests::AGENTS.get() {
        return true;
    }
    #[cfg(desktop)]
    return crate::agents::running();
    #[cfg(not(desktop))]
    false
}

/// Quit, as Control+Q asks: only into the background while AI agents may
/// connect.
#[cfg_attr(not(linux_desktop), allow(dead_code))]
pub(super) fn quit(app: &AppWindow) {
    if stays_for_agents() {
        hide_for_agents(app);
    } else {
        quit_completely(app);
    }
}

/// End the app, whoever uses it: Quit in the tray menu or a desktop's
/// background-apps list, and the button in Settings, AI agents.
pub(super) fn quit_completely(app: &AppWindow) {
    let _ = app.hide();
    end_event_loop();
}

/// Close the main window and stay on for AI agents. Messages in windows of
/// their own stay open, as when the main window is closed.
fn hide_for_agents(app: &AppWindow) {
    if app.window().is_visible() {
        prepare_for_tray(app);
        let _ = app.hide();
    }
    say_it_stays(app);
}

/// Where no icon shows that rmail is still there, a notification says so.
fn say_it_stays(app: &AppWindow) {
    #[cfg(desktop)]
    if !LIFECYCLE.with(|lifecycle| lifecycle.icon_seen.get()) || !crate::tray::is_shown() {
        let words = app.global::<I18n>();
        crate::notifications::ui::tell(
            app,
            crate::notifications::AlertId::StaysForAgents,
            words.invoke_stays_for_agents_title().into(),
            words.invoke_stays_for_agents_body().into(),
            crate::notifications::Route::WINDOW,
        );
    }
    #[cfg(not(desktop))]
    let _ = app;
}

/// Agents may connect from now on, or no longer: show the icon that says so,
/// whatever Settings says about it, or go back to what Settings says.
#[cfg(desktop)]
pub(super) fn agents_changed(app: &AppWindow, runtime: &tokio::runtime::Handle) {
    show_icon(app, runtime);
    // Whichever way the window goes later, or if it never showed.
    #[cfg(feature = "flatpak")]
    describe_background(app, runtime);
    if !stays_for_agents() {
        crate::notifications::ui::take_back(crate::notifications::AlertId::StaysForAgents);
        return;
    }
    let weak = app.as_weak();
    let icon = crate::tray::is_shown();
    let handle = runtime.clone();
    runtime.spawn_blocking(move || {
        // The desktop may have nowhere to show an icon.
        let seen = icon && can_start_hidden(&handle, true) && !cfg!(feature = "flatpak");
        #[cfg(feature = "flatpak")]
        let refused = !matches!(crate::autostart::allow_background(), Ok(true));
        #[cfg(not(feature = "flatpak"))]
        let refused = false;
        let _ = weak.upgrade_in_event_loop(move |app| {
            LIFECYCLE.with(|lifecycle| lifecycle.icon_seen.set(seen));
            app.global::<crate::AgentAccess>()
                .set_background_problem(if refused {
                    crate::ui_message::translated(
                        &app,
                        &UiMessage::plain(
                            "Your desktop did not allow rmail to run in the background, so agents reach it only while it's open.",
                        ),
                    )
                } else {
                    "".into()
                });
        });
    });
}

/// Show the tray icon where the user wants it, and always while AI agents
/// may connect: something has to show that rmail is there.
pub(super) fn show_icon(app: &AppWindow, runtime: &tokio::runtime::Handle) {
    let agents = stays_for_agents();
    crate::tray::set_shown(app, app.get_show_tray_icon() || agents, runtime);
    crate::tray::set_agents(agents);
    follow_windows_in_dock();
}

/// End the event loop, and remember that the app was asked to end.
fn end_event_loop() {
    LIFECYCLE.with(|lifecycle| {
        lifecycle
            .quits_requested
            .set(lifecycle.quits_requested.get() + 1)
    });
    let _ = slint::quit_event_loop();
}

/// Tell the desktop, in the current language, what the Flatpak does while
/// its window is closed: GNOME lists it under Background Apps with this line.
#[cfg(feature = "flatpak")]
pub(super) fn describe_background(app: &AppWindow, runtime: &tokio::runtime::Handle) {
    runtime.spawn(crate::autostart::set_background_status(background_status(
        app,
    )));
}

#[cfg(any(test, feature = "flatpak"))]
fn background_status(app: &AppWindow) -> String {
    app.global::<I18n>()
        .invoke_background_status(stays_for_agents())
        .into()
}

/// Whether the Dock shows the app on macOS. In the background its menu bar
/// icon stands for it alone. It stays while there is a window to come back
/// to, the main one or a message's own, minimized or not, and while no icon
/// would show that it runs. An agent's question isn't such a window: it comes
/// up by itself.
fn belongs_in_dock(main_window: bool, composers: usize, icon: bool) -> bool {
    main_window || composers > 0 || !icon
}

/// Matches the Dock to the windows there are, once the one that is closing
/// is gone.
pub(super) fn follow_windows_in_dock() {
    slint::Timer::single_shot(Duration::ZERO, match_dock);
}

fn match_dock() {
    let main_window = LIFECYCLE.with(|lifecycle| {
        lifecycle
            .window
            .borrow()
            .as_ref()
            .and_then(slint::Weak::upgrade)
            .is_some_and(|app| app.window().is_visible())
    });
    set_in_dock(belongs_in_dock(
        main_window,
        composer::open_windows(),
        crate::tray::is_shown(),
    ));
}

fn set_in_dock(shown: bool) {
    let before = LIFECYCLE.with(|lifecycle| lifecycle.in_dock.replace(Some(shown)));
    #[cfg(not(target_os = "macos"))]
    let _ = before;
    #[cfg(target_os = "macos")]
    if before != Some(shown) && !cfg!(test) {
        macos::show_in_dock(shown);
        // AppKit puts an app that leaves the Dock behind the others, with
        // a question that is open.
        if !shown {
            crate::agents::show_question();
        }
    }
}

/// An agent's question was answered or given up. In the background, or when
/// the user had hidden the app, the app they were in goes on.
#[cfg(desktop)]
pub(super) fn question_closed() {
    #[cfg(target_os = "macos")]
    if !cfg!(test) {
        let veiled = crate::window_chrome::has_veiled_windows();
        if veiled || LIFECYCLE.with(|lifecycle| lifecycle.in_dock.get()) == Some(false) {
            macos::step_back();
        }
        if veiled {
            // Once they are hidden, so they don't flash up.
            slint::Timer::single_shot(UNVEIL_DELAY, crate::window_chrome::unveil_windows);
        }
    }
}

pub(super) fn prepare_for_tray(app: &AppWindow) {
    follow_windows_in_dock();
    let window = app.window();
    let state = (window.is_maximized(), window.is_fullscreen());
    LIFECYCLE.with(|lifecycle| {
        lifecycle.minimized_release.stop();
        lifecycle.released_while_minimized.set(false);
        lifecycle.hidden_state.set(state);
    });
    app.invoke_suspend_rendering(true);
    slint::Timer::single_shot(TRIM_DELAY, release_free_memory);
}

/// A composer window closed. Once the last one is gone, a main window that
/// was closed while they were open ends the application.
pub(super) fn composer_closed() {
    follow_windows_in_dock();
    if LIFECYCLE.with(|lifecycle| lifecycle.quit_after_composers.get())
        && composer::open_windows() == 0
        && !stays_for_agents()
    {
        end_event_loop();
    }
}

pub(super) fn show_from_tray(app: &AppWindow) {
    LIFECYCLE.with(|lifecycle| lifecycle.quit_after_composers.set(false));
    #[cfg(desktop)]
    crate::notifications::ui::take_back(crate::notifications::AlertId::StaysForAgents);
    // Back in the Dock before the window, so it opens as an ordinary app's.
    set_in_dock(true);
    if let Err(error) = app.show() {
        eprintln!("could not restore window: {error}");
        follow_windows_in_dock();
        return;
    }
    let (maximized, fullscreen) = LIFECYCLE.with(|lifecycle| {
        lifecycle.minimized.set(false);
        lifecycle.hidden_state.take()
    });
    restore_window_state(app, maximized, fullscreen);
    app.invoke_suspend_rendering(false);
    app.window().request_redraw();
    for hook in LIFECYCLE.with(|lifecycle| lifecycle.first_show.take()) {
        hook();
    }
}

/// The recreated native window starts out normal, while Slint still records
/// the old state and so ignores a request to set it again. Apply it to the
/// native window directly; Slint follows the resulting resize.
fn restore_window_state(app: &AppWindow, maximized: bool, fullscreen: bool) {
    #[cfg(desktop)]
    if maximized || fullscreen {
        use slint::winit_030::{WinitWindowAccessor, winit::window::Fullscreen};
        let app = app.as_weak();
        // The native window is created again after `show` returns.
        let _ = slint::spawn_local(async move {
            let Some(app) = app.upgrade() else {
                return;
            };
            let Ok(window) = app.window().winit_window().await else {
                return;
            };
            if fullscreen {
                window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            } else {
                window.set_maximized(true);
            }
        });
    }
    #[cfg(mobile)]
    let _ = (app, maximized, fullscreen);
}

/// Bring the window to the user from the tray or another launch: show it if
/// it is hidden, restore it if it is minimized, and ask for focus with the
/// launcher's activation token when one was forwarded.
pub(super) fn activate(app: &AppWindow, activation_token: Option<String>) {
    #[cfg(desktop)]
    crate::window_chrome::unveil_windows();
    #[cfg(target_os = "macos")]
    if !cfg!(test) {
        macos::unhide();
    }
    let window = app.window();
    if !window.is_visible() {
        show_from_tray(app);
    } else if window.is_minimized() {
        window.set_minimized(false);
    }
    #[cfg(desktop)]
    crate::window_chrome::focus(app, activation_token);
    #[cfg(mobile)]
    let _ = activation_token;
}

/// Return memory freed by startup work that ran while the window is hidden,
/// as after a start in the tray. Hiding the window trims on its own.
pub(super) fn trim_while_hidden(app: &AppWindow) {
    if app.window().is_visible() {
        return;
    }
    LIFECYCLE.with(|lifecycle| {
        lifecycle.hidden_trim.start(
            slint::TimerMode::SingleShot,
            HIDDEN_TRIM_DELAY,
            release_free_memory,
        );
    });
}

/// Run `hook` once the window is visible: now, or when a background start
/// first shows it.
pub(super) fn when_first_shown(app: &AppWindow, hook: impl FnOnce() + 'static) {
    if app.window().is_visible() {
        hook();
    } else {
        LIFECYCLE.with(|lifecycle| lifecycle.first_show.borrow_mut().push(Box::new(hook)));
    }
}

/// Follow platform minimize reports. A window that stays minimized releases
/// the same rendering buffers as one closed to the tray, and renders them
/// again as soon as it is restored. Platforms that cannot report minimization
/// (Wayland) keep everything rendered.
#[cfg(desktop)]
pub(crate) fn minimized_changed(app: &AppWindow, minimized: bool) {
    let changed = LIFECYCLE.with(|lifecycle| lifecycle.minimized.replace(minimized) != minimized);
    if !changed {
        return;
    }
    if minimized {
        let app = app.as_weak();
        LIFECYCLE.with(|lifecycle| {
            lifecycle.minimized_release.start(
                slint::TimerMode::SingleShot,
                MINIMIZED_RELEASE_DELAY,
                move || {
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    // Hiding to the tray already released everything.
                    if !LIFECYCLE.with(|lifecycle| lifecycle.minimized.get())
                        || !app.window().is_visible()
                        || app.get_render_suspended()
                    {
                        return;
                    }
                    LIFECYCLE.with(|lifecycle| lifecycle.released_while_minimized.set(true));
                    app.invoke_suspend_rendering(true);
                    slint::Timer::single_shot(TRIM_DELAY, release_free_memory);
                },
            );
        });
        return;
    }
    let resume = LIFECYCLE.with(|lifecycle| {
        lifecycle.minimized_release.stop();
        lifecycle.released_while_minimized.replace(false)
    });
    if resume {
        app.invoke_suspend_rendering(false);
        app.window().request_redraw();
    }
}

/// Whether the window was last reported minimized. Lets the platform event
/// filter skip minimize queries on ordinary frames and resizes.
#[cfg(desktop)]
pub(crate) fn reported_minimized() -> bool {
    LIFECYCLE.with(|lifecycle| lifecycle.minimized.get())
}

/// Whether a background start leaves the user a way back to the window. A
/// tray icon is one: Linux needs a StatusNotifier host for it, which some
/// desktops (GNOME without an extension) do not provide, while macOS
/// always has one. Without the icon, whether turned off or the Flatpak's,
/// opening rmail again brings the window back, and GNOME lists the Flatpak
/// under Background Apps meanwhile.
#[cfg(desktop)]
pub(super) fn can_start_hidden(runtime: &tokio::runtime::Handle, tray_icon: bool) -> bool {
    if cfg!(feature = "flatpak") || !tray_icon {
        return true;
    }
    #[cfg(linux_desktop)]
    return runtime.block_on(status_notifier_host_registered());
    #[cfg(not(linux_desktop))]
    {
        let _ = runtime;
        true
    }
}

#[cfg(linux_desktop)]
async fn status_notifier_host_registered() -> bool {
    use ashpd::zbus;
    let query = async {
        let connection = zbus::Connection::session().await.ok()?;
        let watcher = zbus::Proxy::new(
            &connection,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .await
        .ok()?;
        watcher
            .get_property::<bool>("IsStatusNotifierHostRegistered")
            .await
            .ok()
    };
    matches!(
        tokio::time::timeout(Duration::from_secs(1), query).await,
        Ok(Some(true))
    )
}

/// Return memory once the window has gone to the tray or stayed minimized.
fn release_free_memory() {
    crate::memory::release_free_heap();
}

pub(super) fn register_window_preference_callbacks(
    app: &AppWindow,
    state: &Rc<RefCell<InboxState>>,
    runtime: &tokio::runtime::Handle,
    ui_task_tx: &UiSender<UiTaskUpdate>,
) {
    // Spelling languages, the startup entry and the default email app can also
    // change in the system's own settings, so read them again whenever
    // Settings appears: from the rail, a tab or a shortcut into a settings page.
    #[cfg(desktop)]
    let launch_at_login = LaunchAtLogin::register(app, runtime);
    #[cfg(desktop)]
    let default_email_app = crate::default_email_app::DefaultEmailAppRow::register(app, runtime);
    let app_weak = app.as_weak();
    app.on_settings_shown(move || {
        if let Some(app) = app_weak.upgrade() {
            let window = app.as_weak();
            crate::spelling::settings_shown(move |installed| {
                let _ =
                    window.upgrade_in_event_loop(move |app| app.set_spelling_installed(installed));
            });
            #[cfg(desktop)]
            {
                launch_at_login.refresh(&app, false);
                if let Some(default_email_app) = &default_email_app {
                    default_email_app.refresh(&app);
                }
            }
        }
    });

    let app_weak = app.as_weak();
    let state_for_frame = Rc::clone(state);
    let runtime_for_frame = runtime.clone();
    app.global::<WindowChrome>().on_choose(move |integrated| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        let frame = if integrated {
            window_chrome::WindowFrame::Integrated
        } else {
            window_chrome::WindowFrame::System
        };
        window_chrome::apply_preference(&app, frame);
        let Some(core) = state_for_frame.borrow().core.clone() else {
            app.set_sync_status(UiMessage::plain("Window frame updated for this session."));
            return;
        };
        match runtime_for_frame.block_on(core.set_window_frame(frame.key())) {
            Ok(()) => app.set_sync_status(UiMessage::plain("Window frame preference saved.")),
            Err(error) => app.set_sync_status(UiMessage::detail(
                "Could not save window frame preference: {}",
                error,
            )),
        }
    });

    let app_weak = app.as_weak();
    let state_for_tray_icon = Rc::clone(state);
    let runtime_for_tray_icon = runtime.clone();
    let ui_task_tx_for_tray_icon = ui_task_tx.clone();
    app.on_set_show_tray_icon(move |enabled| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        let generation = begin_toggle(Toggle::TrayIcon);
        app.set_show_tray_icon(enabled);
        show_icon(&app, &runtime_for_tray_icon);
        let Some(core) = state_for_tray_icon.borrow().core.clone() else {
            return;
        };
        let updates = ui_task_tx_for_tray_icon.clone();
        runtime_for_tray_icon.spawn(async move {
            if let Err(error) = core.set_show_tray_icon(enabled).await {
                // Put the icon and its switch back as they were saved, unless
                // they were switched again since.
                let _ = updates
                    .send(UiTaskUpdate {
                        show_tray_icon_failed: Some(ToggleFailure::new(enabled, generation)),
                        ..close_behavior_update(
                            UiMessage::detail("Could not save tray icon preference: {}", error),
                            None,
                        )
                    })
                    .await;
            }
        });
    });

    let app_weak = app.as_weak();
    let state_for_close_setting = Rc::clone(state);
    let runtime_for_close_setting = runtime.clone();
    let ui_task_tx_for_close_setting = ui_task_tx.clone();
    app.on_set_close_to_tray(move |enabled| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        if cfg!(mobile) {
            app.set_close_to_tray(false);
            app.set_sync_status(UiMessage::plain(
                "System tray behavior is unavailable in this package.",
            ));
            return;
        }
        let generation = begin_toggle(Toggle::CloseToTray);
        app.set_close_to_tray(enabled);

        let core = state_for_close_setting.borrow().core.clone();
        let agents = stays_for_agents();
        let icon_shown = app.get_tray_supported() && (app.get_show_tray_icon() || agents);
        app.set_sync_status(UiMessage::plain("Saving close behavior…"));
        let updates = ui_task_tx_for_close_setting.clone();
        runtime_for_close_setting.spawn(async move {
            // The Flatpak may run with its window closed only while the
            // desktop allows it; a refusal turns the switch back off.
            #[cfg(feature = "flatpak")]
            if enabled && let Some(message) = background_refusal().await {
                let _ = updates
                    .send(close_behavior_update(
                        message,
                        Some(ToggleFailure::new(true, generation)),
                    ))
                    .await;
                return;
            }
            let update = match core {
                None => close_behavior_update(
                    UiMessage::plain("Close-to-tray is active for this session."),
                    None,
                ),
                Some(core) => match core.set_close_to_tray(enabled).await {
                    Ok(()) => close_behavior_update(
                        close_behavior_saved(
                            enabled,
                            icon_shown,
                            cfg!(target_os = "macos"),
                            agents,
                        ),
                        None,
                    ),
                    // Restore the setting if the preference could not be
                    // persisted.
                    Err(error) => close_behavior_update(
                        UiMessage::detail("Could not save close behavior: {}", error),
                        Some(ToggleFailure::new(enabled, generation)),
                    ),
                },
            };
            let _ = updates.send(update).await;
        });
    });
}

/// Ask the desktop to let the Flatpak run with its window closed; what to
/// tell the user when it does not.
#[cfg(feature = "flatpak")]
async fn background_refusal() -> Option<UiMessage> {
    match tokio::task::spawn_blocking(crate::autostart::allow_background).await {
        Ok(Ok(true)) => None,
        Ok(Ok(false)) => Some(UiMessage::plain(
            "Your desktop did not allow rmail to run in the background.",
        )),
        Ok(Err(error)) => Some(UiMessage::detail(
            "Could not save close behavior: {}",
            error,
        )),
        Err(error) => Some(UiMessage::detail(
            "Could not save close behavior: {}",
            error,
        )),
    }
}

/// What closing the window does now. `icon_shown`: the tray icon is on and
/// this package has a tray; `menu_bar`: the icon sits in macOS's menu bar.
fn close_behavior_saved(
    enabled: bool,
    icon_shown: bool,
    menu_bar: bool,
    agents: bool,
) -> UiMessage {
    if !enabled && agents {
        UiMessage::plain("Closing the window will quit rmail once AI agents can't connect.")
    } else if !enabled {
        UiMessage::plain("Closing the window will now quit rmail.")
    } else if !icon_shown {
        UiMessage::plain("Closing the window will now keep rmail running in the background.")
    } else if menu_bar {
        UiMessage::plain("Closing the window will now keep rmail in the menu bar.")
    } else {
        UiMessage::plain("Closing the window will now keep rmail in the tray.")
    }
}

/// A close-behavior result for the window: what to tell the user, and the
/// value that did not save, whose switch goes back.
fn close_behavior_update(
    message: UiMessage,
    close_to_tray_failed: Option<ToggleFailure>,
) -> UiTaskUpdate {
    UiTaskUpdate {
        message,
        accounts: None,
        calendar_connections: None,
        carddav_connections: None,
        calendar_error: None,
        account_removal: None,
        clear_account_form: false,
        finishes_oauth: false,
        finishes_account_setup: false,
        close_to_tray_failed,
        show_tray_icon_failed: None,
    }
}

/// The "Start automatically" switch. The operating system's startup list is
/// read and written on the blocking pool; one lock and a request counter keep
/// overlapping toggles and refreshes from applying out of order.
#[cfg(desktop)]
#[derive(Clone)]
struct LaunchAtLogin {
    supported: bool,
    runtime: tokio::runtime::Handle,
    lock: Arc<Mutex<()>>,
    requests: Arc<std::sync::atomic::AtomicU64>,
}

#[cfg(desktop)]
impl LaunchAtLogin {
    fn register(app: &AppWindow, runtime: &tokio::runtime::Handle) -> Self {
        let this = Self {
            supported: crate::autostart::supported(),
            runtime: runtime.clone(),
            lock: Arc::default(),
            requests: Arc::default(),
        };
        app.set_launch_at_login_available(this.supported);
        if !this.supported {
            return this;
        }
        this.refresh(app, true);
        let toggle = this.clone();
        let app_weak = app.as_weak();
        app.on_set_launch_at_login(move |enabled| {
            if app_weak.upgrade().is_some() {
                toggle.set(app_weak.clone(), enabled);
            }
        });
        this
    }

    /// Read the entry into the switch. At startup, also re-point an entry
    /// whose executable was moved or replaced.
    fn refresh(&self, app: &AppWindow, repair: bool) {
        if !self.supported {
            return;
        }
        let this = self.clone();
        let app = app.as_weak();
        self.runtime.spawn_blocking(move || {
            use std::sync::atomic::Ordering;
            let _guard = this
                .lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let requests = this.requests.load(Ordering::SeqCst);
            if repair && let Err(error) = crate::autostart::repair() {
                eprintln!("could not update the sign-in entry: {error}");
            }
            match crate::autostart::is_enabled() {
                // A toggle requested meanwhile reports its own result.
                Ok(enabled) if this.requests.load(Ordering::SeqCst) == requests => {
                    let _ = app.upgrade_in_event_loop(move |app| app.set_launch_at_login(enabled));
                }
                Ok(_) => {}
                Err(error) => eprintln!("could not read the sign-in entry: {error}"),
            }
        });
    }

    fn set(&self, app: slint::Weak<AppWindow>, enabled: bool) {
        use std::sync::atomic::Ordering;
        let request = self.requests.fetch_add(1, Ordering::SeqCst) + 1;
        let this = self.clone();
        self.runtime.spawn_blocking(move || {
            let _guard = this
                .lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Only the latest request is applied; it supersedes this one.
            if this.requests.load(Ordering::SeqCst) != request {
                return;
            }
            use crate::autostart::Applied;
            let result = crate::autostart::set_enabled(enabled).map_err(|error| error.to_string());
            let actual = crate::autostart::is_enabled()
                .unwrap_or(enabled == matches!(result, Ok(Applied::Done)));
            let _ = app.upgrade_in_event_loop(move |app| {
                app.set_launch_at_login(actual);
                app.set_sync_status(match result {
                    Ok(Applied::Done) if enabled => {
                        UiMessage::plain("rmail will start when you sign in.")
                    }
                    Ok(Applied::Done) => {
                        UiMessage::plain("rmail will no longer start when you sign in.")
                    }
                    Ok(Applied::NeedsApproval) => UiMessage::plain(
                        "Allow rmail under Login Items in System Settings to finish.",
                    ),
                    Err(error) => UiMessage::detail("Could not change startup behavior: {}", error),
                });
            });
        });
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};

    /// A platform with no event loop. Slint keeps only one event loop proxy
    /// for the whole test process, so it has none, and the app's own
    /// requests to quit are counted instead.
    struct Headless(Rc<MinimalSoftwareWindow>);

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    /// An app window on that platform, with a runtime.
    fn headless_app() -> (AppWindow, tokio::runtime::Runtime) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window))).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        (AppWindow::new().unwrap(), runtime)
    }

    thread_local! {
        /// AI agents may connect, as far as this test's thread knows.
        pub(super) static AGENTS: Cell<bool> = const { Cell::new(false) };
    }

    #[test]
    fn the_dock_keeps_the_app_while_something_needs_it_there() {
        for (main_window, composers, icon, shown) in [
            (true, 0, true, true),
            (true, 0, false, true),
            (false, 0, true, false),
            // A message being written, or nothing else that shows it runs.
            (false, 1, true, true),
            (false, 0, false, true),
        ] {
            assert_eq!(
                belongs_in_dock(main_window, composers, icon),
                shown,
                "{main_window} {composers} {icon}"
            );
        }
    }

    #[test]
    fn the_dock_icon_goes_with_the_window_and_comes_back_with_it() {
        let (app, _) = headless_app();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        create_and_register_window_lifecycle(&app, runtime.handle()).unwrap();
        let in_dock = || {
            slint::platform::update_timers_and_animations();
            LIFECYCLE.with(|lifecycle| lifecycle.in_dock.get()).unwrap()
        };
        let close = || {
            app.window()
                .dispatch_event(slint::platform::WindowEvent::CloseRequested);
            assert!(!app.window().is_visible());
        };
        // Closing to the menu bar, with no agents about.
        app.set_close_to_tray(true);
        app.set_show_tray_icon(true);
        show_icon(&app, runtime.handle());
        app.show().unwrap();
        assert!(in_dock());
        close();
        assert!(!in_dock());
        activate(&app, None);
        assert!(in_dock());

        // Closing and quitting while agents may connect, whose icon shows
        // whatever Settings says.
        app.set_close_to_tray(false);
        app.set_show_tray_icon(false);
        AGENTS.set(true);
        show_icon(&app, runtime.handle());
        close();
        assert!(!in_dock());
        activate(&app, None);
        quit(&app);
        assert!(!in_dock());

        // The icon goes: the Dock has to show that rmail runs.
        AGENTS.set(false);
        show_icon(&app, runtime.handle());
        assert!(in_dock());
    }

    #[test]
    fn only_the_user_s_quit_gives_way_to_agents() {
        for (from, agents, stays) in [
            (QuitFrom::User, true, true),
            (QuitFrom::User, false, false),
            // A logout, restart or shutdown is never held up.
            (QuitFrom::Session, true, false),
            (QuitFrom::Session, false, false),
        ] {
            assert_eq!(stays_after_quit(from, agents), stays, "{from:?} {agents}");
        }
    }

    #[test]
    fn closing_and_quitting_leave_rmail_on_for_agents() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        #[allow(deprecated)]
        Headless(window).set_event_loop_quit_on_last_window_closed(false);
        let app = AppWindow::new().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        create_and_register_window_lifecycle(&app, runtime.handle()).unwrap();
        // "Keep running" is off, and stays off.
        app.set_close_to_tray(false);
        assert_eq!(background_status(&app), "Checking for new mail");
        AGENTS.set(true);
        // Also when the page in Settings was never opened.
        assert_eq!(
            background_status(&app),
            "Answering AI agents, checking mail"
        );
        app.show().unwrap();
        app.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        assert!(!app.window().is_visible());
        activate(&app, None);
        assert!(app.window().is_visible());
        quit(&app);
        assert!(!app.window().is_visible());
        composer_closed();
        assert_eq!(quits(), 0);
        assert!(!app.get_close_to_tray());

        // The tray menu and Settings end it all the same.
        quit_completely(&app);
        assert_eq!(quits(), 1);

        // With the server off, quitting quits.
        AGENTS.set(false);
        activate(&app, None);
        quit(&app);
        assert_eq!(quits(), 2);
    }

    fn quits() -> u32 {
        LIFECYCLE.with(|lifecycle| lifecycle.quits_requested.get())
    }

    #[test]
    fn close_behavior_message_names_where_rmail_stays() {
        let key = |enabled, icon_shown, menu_bar| {
            close_behavior_saved(enabled, icon_shown, menu_bar, false).key()
        };
        assert_eq!(
            key(false, true, false),
            "Closing the window will now quit rmail."
        );
        assert_eq!(
            key(true, true, false),
            "Closing the window will now keep rmail in the tray."
        );
        // Agents keep it running whatever this switch says.
        assert_eq!(
            close_behavior_saved(false, true, false, true).key(),
            "Closing the window will quit rmail once AI agents can't connect."
        );
        // macOS shows the icon in the menu bar.
        assert_eq!(
            key(true, true, true),
            "Closing the window will now keep rmail in the menu bar."
        );
        // With no icon (switched off, or no tray in this package) nothing
        // keeps it in a tray or menu bar.
        for menu_bar in [false, true] {
            assert_eq!(
                key(true, false, menu_bar),
                "Closing the window will now keep rmail running in the background."
            );
        }
    }

    #[test]
    fn closing_hides_without_tray_when_background_is_on() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        // What `run_event_loop_until_quit`, which the app always runs,
        // does: a hidden last window does not end the loop.
        #[allow(deprecated)]
        Headless(window).set_event_loop_quit_on_last_window_closed(false);
        let app = AppWindow::new().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        create_and_register_window_lifecycle(&app, runtime.handle()).unwrap();
        // Running in the background with no icon to bring the window back.
        app.set_close_to_tray(true);
        app.set_show_tray_icon(false);
        assert!(!crate::tray::is_shown());
        app.show().unwrap();
        assert!(app.window().is_visible());

        app.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        assert!(!app.window().is_visible());
        assert_eq!(quits(), 0, "closing must not quit");

        // Opening rmail again, which is all there is to do now, shows it.
        activate(&app, None);
        assert!(app.window().is_visible());
        assert_eq!(quits(), 0);

        // With background off, the same close quits.
        app.set_close_to_tray(false);
        app.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        assert_eq!(quits(), 1);
    }

    #[test]
    fn mobile_and_the_flatpak_have_no_tray() {
        assert!(tray_available(false, false));
        assert!(!tray_available(true, false));
        assert!(!tray_available(false, true));
        let (app, runtime) = headless_app();
        create_and_register_window_lifecycle(&app, runtime.handle()).unwrap();
        assert_eq!(
            app.get_tray_supported(),
            tray_available(cfg!(mobile), cfg!(feature = "flatpak"))
        );
    }

    #[test]
    fn a_failed_save_puts_back_only_what_was_not_changed_since() {
        // The save of "on" failed: put "off" back while that is the latest toggle.
        assert_eq!(restored(true, true, 3, 3), Some(false));
        assert_eq!(restored(false, true, 3, 3), None);
        assert_eq!(restored(false, false, 3, 3), Some(true));
        assert_eq!(restored(true, true, 3, 4), None);

        let (app, runtime) = headless_app();
        let runtime = runtime.handle();
        // Toggled on (that save fails, late), off, then on again.
        let toggle = |app: &AppWindow, on: bool| {
            app.set_show_tray_icon(on);
            app.set_close_to_tray(on);
            (
                ToggleFailure {
                    failed: on,
                    generation: begin_toggle(Toggle::TrayIcon),
                },
                ToggleFailure {
                    failed: on,
                    generation: begin_toggle(Toggle::CloseToTray),
                },
            )
        };
        let (first_tray, first_close) = toggle(&app, true);
        toggle(&app, false);
        toggle(&app, true);
        revert_failed_toggles(&app, runtime, Some(first_tray), Some(first_close));
        assert!(app.get_show_tray_icon(), "the latest choice stands");
        assert!(app.get_close_to_tray(), "the latest choice stands");

        // A failure of the latest toggle puts the old value back.
        let (tray, close) = toggle(&app, false);
        let (tray_on, close_on) = (
            ToggleFailure {
                failed: false,
                ..tray
            },
            ToggleFailure {
                failed: false,
                ..close
            },
        );
        revert_failed_toggles(&app, runtime, Some(tray_on), Some(close_on));
        assert!(app.get_show_tray_icon());
        assert!(app.get_close_to_tray());
        // Nothing failed, nothing changes.
        revert_failed_toggles(&app, runtime, None, None);
        assert!(app.get_show_tray_icon());
    }
}
