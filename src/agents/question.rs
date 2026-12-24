//! Asking the user whether an agent may have a file. The server asks and the
//! window answers; anything but an answer counts as a no.

use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::oneshot;

/// What the user is shown before they decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub agent: String,
    pub file: String,
    pub size: String,
    pub sender: String,
    pub subject: String,
    pub account: String,
    /// The folder's full path and the file's name in it.
    pub destination: String,
    pub account_id: i64,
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
