//! Who is working on a draft: the user, in a composer, or an AI agent, for
//! the length of one call. A composer's unsaved edits are nowhere in the
//! database, so while one has a draft open no agent may change or send the
//! copy stored there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    /// This many composers. A draft moving between windows is briefly in two.
    User(usize),
    Agent,
}

#[derive(Default)]
struct Holds {
    drafts: Mutex<HashMap<i64, Holder>>,
    /// Goes up as a composer takes a draft.
    openings: Mutex<HashMap<i64, u64>>,
    released: Notify,
}

#[derive(Clone, Default)]
pub(crate) struct DraftHolds(Arc<Holds>);

/// Keeps a draft for its holder until dropped.
pub struct DraftHold {
    holds: DraftHolds,
    draft_id: i64,
}

impl DraftHold {
    pub fn draft_id(&self) -> i64 {
        self.draft_id
    }
}

impl DraftHolds {
    fn drafts(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Holder>> {
        self.0.drafts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn openings_by_draft(&self) -> std::sync::MutexGuard<'_, HashMap<i64, u64>> {
        self.0
            .openings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn count_opening(&self, draft_id: i64) {
        *self.openings_by_draft().entry(draft_id).or_default() += 1;
    }

    /// Goes up when the user opens the draft. Another number than before says
    /// they did meanwhile, closed again or not.
    pub(crate) fn openings(&self, draft_id: i64) -> u64 {
        self.openings_by_draft()
            .get(&draft_id)
            .copied()
            .unwrap_or_default()
    }

    fn hold(&self, draft_id: i64) -> DraftHold {
        DraftHold {
            holds: self.clone(),
            draft_id,
        }
    }

    /// Takes the draft for the user, once an agent's call on it is over.
    pub(crate) async fn for_user(&self, draft_id: i64) -> DraftHold {
        // Counted when they ask, and again when they have it: an agent that
        // looks at the count between the two sees another one later.
        self.count_opening(draft_id);
        let hold = self.take_for_user(draft_id).await;
        self.count_opening(draft_id);
        hold
    }

    async fn take_for_user(&self, draft_id: i64) -> DraftHold {
        loop {
            let released = self.0.released.notified();
            tokio::pin!(released);
            // Listens from here on, so a release right after the look below
            // isn't missed.
            released.as_mut().enable();
            {
                let mut drafts = self.drafts();
                match drafts.get_mut(&draft_id) {
                    Some(Holder::Agent) => {}
                    Some(Holder::User(composers)) => {
                        *composers += 1;
                        return self.hold(draft_id);
                    }
                    None => {
                        drafts.insert(draft_id, Holder::User(1));
                        return self.hold(draft_id);
                    }
                }
            }
            released.await;
        }
    }

    /// Takes the draft for an agent's call, unless someone has it.
    pub(crate) fn for_agent(&self, draft_id: i64) -> Option<DraftHold> {
        let mut drafts = self.drafts();
        if drafts.contains_key(&draft_id) {
            return None;
        }
        drafts.insert(draft_id, Holder::Agent);
        Some(self.hold(draft_id))
    }
}

impl Drop for DraftHold {
    fn drop(&mut self) {
        let mut drafts = self.holds.drafts();
        match drafts.get_mut(&self.draft_id) {
            Some(Holder::User(composers)) if *composers > 1 => *composers -= 1,
            _ => {
                drafts.remove(&self.draft_id);
            }
        }
        drop(drafts);
        self.holds.0.released.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn an_agent_waits_for_nobody_and_the_user_only_for_a_call() {
        let holds = DraftHolds::default();
        let first = holds.for_user(1).await;
        let second = holds.for_user(1).await;
        assert!(holds.for_agent(1).is_none(), "a composer has it");
        assert!(holds.for_agent(2).is_some(), "another draft is free");
        drop(first);
        assert!(holds.for_agent(1).is_none(), "one composer still has it");
        drop(second);

        let call = holds.for_agent(1).unwrap();
        assert!(holds.for_agent(1).is_none(), "one call at a time");
        let waiting = tokio::spawn({
            let holds = holds.clone();
            async move { holds.for_user(1).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished());
        drop(call);
        let opened = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(opened.draft_id(), 1);
        assert!(holds.for_agent(1).is_none());
        drop(opened);
        assert_eq!(holds.openings(2), 0, "only an agent had it");

        // Asked for while an agent has it, and given after the agent looked:
        // the count is another one by then.
        let call = holds.for_agent(1).unwrap();
        let waiting = tokio::spawn({
            let holds = holds.clone();
            async move { drop(holds.for_user(1).await) }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let looked = holds.openings(1);
        drop(call);
        waiting.await.unwrap();
        assert_ne!(holds.openings(1), looked);
    }
}
