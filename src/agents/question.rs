//! Asking the user whether an agent may have a file, or send one. The server asks and the
//! window answers; anything but an answer counts as a no.

use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::oneshot;

/// What the user is shown before they decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub agent: String,
    pub subject: String,
    pub account: String,
    pub wants: Wants,
}

/// What the agent wants to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wants {
    /// Save an attachment of a message.
    Save {
        file: String,
        size: String,
        sender: String,
        /// The folder's full path and the file's name in it.
        destination: String,
    },
    /// Send a draft with files it attached.
    Send {
        /// Everyone who gets it, Cc and Bcc too.
        recipients: Vec<String>,
        /// Each file's name and size.
        files: Vec<String>,
    },
}

/// Puts questions in front of the user.
pub(crate) trait Asker: Send + Sync {
    /// Shows question `id`. `answer` is dropped when it can't be shown.
    fn show(&self, id: u64, question: Question, answer: oneshot::Sender<bool>);
    /// Takes question `id` off the screen, if it's still there.
    fn withdraw(&self, id: u64);
}

/// Takes the question back when the asking ends, however it does.
struct Shown<'a> {
    asker: &'a dyn Asker,
    id: u64,
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        self.asker.withdraw(self.id);
    }
}

/// Asks the user, until this future is dropped. `None` when the question
/// couldn't be shown.
pub(crate) async fn ask(asker: &dyn Asker, question: Question) -> Option<bool> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let shown = Shown {
        asker,
        id: NEXT.fetch_add(1, Ordering::Relaxed),
    };
    let (answer, answered) = oneshot::channel();
    asker.show(shown.id, question, answer);
    answered.await.ok()
}
