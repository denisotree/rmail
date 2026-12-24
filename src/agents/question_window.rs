//! The window that asks the user whether an agent may have a file
//! (ui/agent-question.slint), and the notification that points to it.

use super::question::{Asker, Question, Wants};
use crate::{AgentQuestionWindow, AppTheme, AppWindow, I18n, notifications};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, winit_030::WinitWindowAccessor};
use std::{cell::RefCell, time::Duration};
use tokio::sync::oneshot;

/// How long Allow stays off after the window opens.
const ALLOW_AFTER: Duration = Duration::from_millis(800);

struct Open {
    id: u64,
    window: AgentQuestionWindow,
}

thread_local! {
    static APP: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Questions open over `app`'s look from now on.
pub(crate) fn register(app: &AppWindow) {
    APP.with(|slot| *slot.borrow_mut() = Some(app.as_weak()));
}

/// Asks in a window of its own.
pub(crate) struct Windows;

impl Asker for Windows {
    fn show(&self, id: u64, question: Question, answer: oneshot::Sender<bool>) {
        // When this can't run, `answer` goes with it, which says so.
        let _ = slint::invoke_from_event_loop(move || open(id, question, answer));
    }

    fn withdraw(&self, id: u64) {
        let _ = slint::invoke_from_event_loop(move || close(id));
    }
}

fn open(id: u64, question: Question, answer: oneshot::Sender<bool>) {
    let Some(app) = APP.with(|app| app.borrow().as_ref().and_then(slint::Weak::upgrade)) else {
        return;
    };
    // Given up before it could open.
    if answer.is_closed() {
        return;
    }
    crate::window_chrome::veil_hidden_windows();
    let window = match crate::window_chrome::composer_window(AgentQuestionWindow::new) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("could not ask about an agent's request: {error}");
            crate::window_chrome::unveil_windows();
            return;
        }
    };
    crate::theme::copy_theme(&app.global::<AppTheme>(), &window.global::<AppTheme>());
    fill(&window, &question);
    window.set_theme(app.get_theme_mode());

    let answer = std::rc::Rc::new(RefCell::new(Some(answer)));
    let reply = move |allowed: bool| {
        if let Some(answer) = answer.borrow_mut().take() {
            let _ = answer.send(allowed);
        }
    };
    let on_close = reply.clone();
    window.window().on_close_requested(move || {
        on_close(false);
        slint::CloseRequestResponse::HideWindow
    });
    let weak = window.as_weak();
    window.on_answered(move |allowed| {
        reply(allowed);
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
    });
    if let Err(error) = window.show() {
        eprintln!("could not ask about an agent's request: {error}");
        crate::window_chrome::unveil_windows();
        return;
    }
    let weak = window.as_weak();
    slint::Timer::single_shot(ALLOW_AFTER, move || {
        if let Some(window) = weak.upgrade() {
            window.set_ready(true);
        }
    });
    let words = app.global::<I18n>();
    notifications::ui::tell(
        &app,
        notifications::AlertId::AgentQuestion,
        words
            .invoke_agent_question_title(
                question.agent.as_str().into(),
                matches!(question.wants, Wants::Send { .. }),
            )
            .into(),
        match &question.wants {
            Wants::Save { file, .. } => format!("{file} · {}", question.account),
            Wants::Send { files, .. } => format!("{} · {}", files.join(", "), question.account),
        },
        notifications::Route::AGENT_QUESTION,
    );
    OPEN.with(|open| *open.borrow_mut() = Some(Open { id, window }));
    bring_forward();
}

fn fill(window: &AgentQuestionWindow, question: &Question) {
    window.set_agent(question.agent.as_str().into());
    window.set_subject(question.subject.as_str().into());
    window.set_account(question.account.as_str().into());
    let list = |texts: &[String]| {
        let texts = texts.iter().map(SharedString::from).collect::<Vec<_>>();
        ModelRc::new(VecModel::from(texts))
    };
    match &question.wants {
        Wants::Save {
            file,
            size,
            sender,
            destination,
        } => {
            window.set_file(file.as_str().into());
            window.set_size(size.as_str().into());
            window.set_sender(sender.as_str().into());
            window.set_destination(destination.as_str().into());
        }
        Wants::Send { recipients, files } => {
            window.set_sending(true);
            window.set_recipients(list(recipients));
            window.set_files(list(files));
        }
    }
}

/// Puts the open question in front, as a click on its notification asks.
/// False when there is none.
pub(crate) fn bring_forward() -> bool {
    let Some(weak) = OPEN.with(|open| open.borrow().as_ref().map(|open| open.window.as_weak()))
    else {
        return false;
    };
    let _ = slint::spawn_local(async move {
        if let Some(window) = weak.upgrade()
            && let Ok(native) = window.window().winit_window().await
        {
            native.set_minimized(false);
            crate::window_chrome::bring_alone_to_front(&native);
        }
    });
    true
}

/// Takes question `id` off the screen, answered or given up.
fn close(id: u64) {
    let closed = OPEN.with(|open| {
        let mut open = open.borrow_mut();
        if open.as_ref().is_some_and(|open| open.id == id) {
            open.take()
        } else {
            None
        }
    });
    if let Some(open) = closed {
        let _ = open.window.hide();
        notifications::ui::take_back(notifications::AlertId::AgentQuestion);
        crate::window_controller::question_closed();
    }
}
