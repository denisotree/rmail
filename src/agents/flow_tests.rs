//! Whole calls, from what an agent passes to the bridge to what changes in
//! the mail store: rights, files both ways and sending. Only the user's
//! answer to a question is made up.

use super::{
    bridge::Call,
    protocol::{Channel, Response},
    question::{Asker, Question, Wants},
    server::{Shared, serve},
};
use rmail_core::{
    Core,
    models::{AgentAccountAccess, AgentOutcome},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{oneshot, watch};

/// What the user does with a question.
#[derive(Clone, Copy, PartialEq)]
enum User {
    Allows,
    Denies,
    Ignores,
    /// The window can't open.
    Unreachable,
}

struct TestAsker {
    user: Mutex<User>,
    asked: Mutex<Vec<Question>>,
    waiting: Mutex<Vec<oneshot::Sender<bool>>>,
    withdrawn: Mutex<usize>,
    shown: tokio::sync::Notify,
}

impl Asker for TestAsker {
    fn show(&self, _id: u64, question: Question, answer: oneshot::Sender<bool>) {
        self.asked.lock().unwrap().push(question);
        match *self.user.lock().unwrap() {
            User::Allows => answer.send(true).unwrap(),
            User::Denies => answer.send(false).unwrap(),
            User::Ignores => self.waiting.lock().unwrap().push(answer),
            User::Unreachable => {}
        }
        self.shown.notify_one();
    }

    fn withdraw(&self, _id: u64) {
        *self.withdrawn.lock().unwrap() += 1;
    }
}

struct World {
    core: Arc<Core>,
    asker: Arc<TestAsker>,
    shared: Arc<Shared>,
    stop: watch::Sender<bool>,
    dir: tempfile::TempDir,
}

/// Account 1 has every right and account 2 may only be read; 3 is closed.
/// Each has an Inbox (10), Archive (11), Spam (12) and Trash (13), its
/// numbers in the hundreds, with one message under the folder's number. The
/// Inbox ones have an attachment by the same number.
async fn world() -> World {
    world_asking_for(Duration::from_millis(300)).await
}

/// A world whose questions stay up for `question_timeout`.
async fn world_asking_for(question_timeout: Duration) -> World {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::start(rmail_core::config::Paths::for_tests(&dir.path().join("p")))
            .await
            .unwrap(),
    );
    let file = dir.path().join("cached.bin");
    std::fs::write(&file, vec![9_u8; 300_000]).unwrap();
    let mut sql = String::from("INSERT INTO labels (id, name, keyword) VALUES (7, 'L', 'l');");
    for account in 1..=3 {
        sql.push_str(&format!(
            "INSERT INTO accounts (id, email, provider, auth_kind, username, incoming_host,
                incoming_port, smtp_host, smtp_port, created_at, mail_protocol, settings_json)
             VALUES ({account}, 'me{account}@test.dev', 'generic', 'password', 'me', 'h', 993,
                'h', 587, 0, 'imap',
                '{{\"connection\":{{\"incomingSecurity\":\"tls\",\"smtpSecurity\":\"tls\"}}}}');"
        ));
        for (folder, name, role) in [
            (10, "INBOX", "inbox"),
            (11, "Archive", "archive"),
            (12, "Spam", "spam"),
            (13, "Trash", "trash"),
        ] {
            let id = account * 100 + folder;
            sql.push_str(&format!(
                "INSERT INTO folders (id, account_id, path, role)
                    VALUES ({id}, {account}, '{name}', '{role}');
                 INSERT INTO threads (id, account_id, subject_norm, unread_count, last_message_at)
                    VALUES ({id}, {account}, 's', 1, 1000);
                 INSERT INTO messages (id, thread_id, account_id, folder_id, uid, message_id,
                    subject, from_addr, date, is_read, is_automated, is_draft, is_outgoing,
                    body_state)
                    VALUES ({id}, {id}, {account}, {id}, {id}, 'mid-{id}', 'plans {name}',
                    'ana@example.com', 1000, 0, 0, 0, 0, 'cached');
                 INSERT INTO message_folders (message_id, folder_id) VALUES ({id}, {id});
                 INSERT INTO message_bodies (message_id, text_body) VALUES ({id}, 'hello plans');"
            ));
        }
        let id = account * 100 + 10;
        sql.push_str(&format!(
            "INSERT INTO attachments (id, message_id, filename, mime_type, size, file_path)
             VALUES ({id}, {id}, '../a\u{202E}b.pdf', 'application/pdf', 300000, '{}');
             UPDATE messages SET has_attachments = 1 WHERE id = {id};",
            file.display()
        ));
    }
    core.db
        .write(move |conn| {
            conn.execute_batch(&sql)?;
            for account in 1..=3 {
                for folder in 10..=13 {
                    rmail_core::db::repo::search::index_message(conn, account * 100 + folder)?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    core.update_agent_access(|access| {
        access.enabled = true;
        access.can_read_calendar = true;
        access.can_read_contacts = true;
        access.accounts.insert(1, everything());
        access.accounts.insert(
            2,
            AgentAccountAccess {
                allowed: true,
                ..Default::default()
            },
        );
    })
    .await
    .unwrap();
    let asker = Arc::new(TestAsker {
        user: Mutex::new(User::Denies),
        asked: Mutex::default(),
        waiting: Mutex::default(),
        withdrawn: Mutex::default(),
        shown: Default::default(),
    });
    let (stop, stopped) = watch::channel(false);
    let shared = Arc::new(Shared::for_tests(
        Arc::clone(&core),
        Arc::clone(&asker) as Arc<dyn Asker>,
        dir.path().join("uploads"),
        stopped,
        question_timeout,
    ));
    World {
        core,
        asker,
        shared,
        stop,
        dir,
    }
}

fn everything() -> AgentAccountAccess {
    AgentAccountAccess {
        allowed: true,
        can_write_drafts: true,
        can_send: true,
        can_mark: true,
        can_move: true,
        can_label: true,
        hides_trash: false,
    }
}

impl World {
    async fn call(&self, tool: &str, arguments: Value) -> Response {
        let call = match Call::prepare(
            "Test agent".into(),
            tool.into(),
            arguments.as_object().unwrap().clone(),
        ) {
            Ok(call) => call,
            Err(error) => return Response::error(error),
        };
        let (agent, app) = tokio::io::duplex(8 * 1024);
        let shared = Arc::clone(&self.shared);
        let app = tokio::spawn(async move { serve(&shared, Channel::new(app)).await });
        let response = call.over(Channel::new(agent)).await;
        tokio::time::timeout(Duration::from_secs(10), app)
            .await
            .expect("the app's side ends too")
            .unwrap();
        response
    }

    async fn works(&self, tool: &str, arguments: Value) -> Value {
        let response = self.call(tool, arguments).await;
        assert!(!response.is_error, "{tool}: {}", response.text);
        response.structured.unwrap()
    }

    async fn refused(&self, tool: &str, arguments: Value, why: &str) {
        let response = self.call(tool, arguments).await;
        assert!(response.is_error, "{tool} worked: {}", response.text);
        assert!(response.text.contains(why), "{tool}: {}", response.text);
        assert!(response.structured.is_none());
    }

    async fn rights(
        &self,
        account: i64,
        change: impl FnOnce(&mut AgentAccountAccess) + Send + 'static,
    ) {
        self.core
            .update_agent_access(move |access| {
                change(access.accounts.entry(account).or_default());
            })
            .await
            .unwrap();
    }

    fn user(&self, user: User) {
        *self.asker.user.lock().unwrap() = user;
    }

    /// A folder for the agent to save into, by its real path.
    fn downloads(&self) -> PathBuf {
        let path = self.dir.path().join("downloads");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::canonicalize(path).unwrap()
    }

    async fn sends(&self) -> i64 {
        self.core
            .db
            .read(|conn| {
                Ok(conn.query_row(
                    "SELECT COUNT(*) FROM pending_actions WHERE kind = 'send'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    fn no_uploads_left(&self) {
        let left = std::fs::read_dir(self.dir.path().join("uploads"))
            .map(|entries| entries.count())
            .unwrap_or_default();
        assert_eq!(left, 0);
    }
}

fn draft(account: i64) -> Value {
    json!({
        "account_id": account, "to": ["alex@example.com"], "subject": "Plans", "text": "Hi",
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn each_right_counts_in_its_own_account_only() {
    let world = world().await;
    // What each right opens, given the account.
    type Case = (
        &'static str,
        fn(i64) -> Value,
        fn(&mut AgentAccountAccess),
        &'static str,
    );
    let cases: [Case; 4] = [
        (
            "mark_messages",
            |account| json!({ "message_ids": [account * 100 + 10], "read": true }),
            |rights| rights.can_mark = !rights.can_mark,
            "Marking messages is off",
        ),
        (
            "label_messages",
            |account| json!({ "message_ids": [account * 100 + 10], "add": [7] }),
            |rights| rights.can_label = !rights.can_label,
            "Labeling messages is off",
        ),
        (
            "move_messages",
            |account| json!({ "message_ids": [account * 100 + 10], "to": "archive" }),
            |rights| rights.can_move = !rights.can_move,
            "Moving messages is off",
        ),
        (
            "create_draft",
            draft,
            |rights| rights.can_write_drafts = !rights.can_write_drafts,
            "Writing drafts is off",
        ),
    ];
    for (tool, arguments, flip, off) in cases {
        // Account 2 can be read, and nothing else.
        world.refused(tool, arguments(2), off).await;
        // Taken from 1 and given to 2, it follows the account.
        world.rights(1, flip).await;
        world.rights(2, flip).await;
        world.refused(tool, arguments(1), off).await;
        world.works(tool, arguments(2)).await;
        world.rights(1, flip).await;
        world.works(tool, arguments(1)).await;
        // Closed whatever else it is allowed.
        world
            .rights(3, |rights| {
                *rights = everything();
                rights.allowed = false;
            })
            .await;
        world
            .refused(tool, arguments(3), "isn't available to agents")
            .await;
        world.rights(2, flip).await;
    }
    // One account without the right keeps the others' messages as they are.
    world
        .refused(
            "mark_messages",
            json!({ "message_ids": [111, 211], "flagged": true }),
            "Marking messages is off",
        )
        .await;
    let message = world
        .works("read_message", json!({ "message_id": 111 }))
        .await;
    assert_eq!(message["starred"], false);

    // Reading: accounts allowed, and the two switches of their own.
    let accounts = world.works("list_accounts", json!({})).await;
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 2);
    world
        .works("read_message", json!({ "message_id": 211 }))
        .await;
    world
        .refused(
            "read_message",
            json!({ "message_id": 310 }),
            "isn't available",
        )
        .await;
    world
        .works("search_contacts", json!({ "query": "ana" }))
        .await;
    world.works("list_events", json!({})).await;
    world
        .core
        .update_agent_access(|access| {
            access.can_read_calendar = false;
        })
        .await
        .unwrap();
    world
        .works("search_contacts", json!({ "query": "ana" }))
        .await;
    world
        .refused("list_events", json!({}), "calendar is off")
        .await;
    world
        .core
        .update_agent_access(|access| {
            access.can_read_calendar = true;
            access.can_read_contacts = false;
        })
        .await
        .unwrap();
    world.works("list_events", json!({})).await;
    world
        .refused(
            "search_contacts",
            json!({ "query": "ana" }),
            "contacts is off",
        )
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn spam_is_closed_to_every_tool() {
    let world = world().await;
    let closed = "isn't available to agents";
    let folders = world
        .works("list_folders", json!({ "account_id": 1 }))
        .await;
    let ids = folders["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|folder| folder["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert!(ids.contains(&113) && !ids.contains(&112), "{ids:?}");
    world
        .refused("list_messages", json!({ "folder_id": 112 }), closed)
        .await;
    world
        .refused("read_message", json!({ "message_id": 112 }), closed)
        .await;
    world
        .refused(
            "read_conversation",
            json!({ "conversation_id": 112 }),
            closed,
        )
        .await;
    world
        .refused(
            "search_messages",
            json!({ "query": "plans", "folder_id": 112 }),
            closed,
        )
        .await;
    for query in ["plans", "in:spam plans"] {
        let found = world
            .works(
                "search_messages",
                json!({ "query": query, "account_id": 1 }),
            )
            .await;
        let found = found["messages"].as_array().unwrap().clone();
        assert!(
            found.iter().all(|message| message["id"] != 112),
            "{found:?}"
        );
        assert_eq!(query != "plans", found.is_empty(), "{query}: {found:?}");
    }
    world.user(User::Allows);
    world
        .refused(
            "save_attachment",
            json!({ "message_id": 112, "attachment_id": 1, "folder": world.downloads() }),
            closed,
        )
        .await;
    world
        .refused(
            "mark_messages",
            json!({ "message_ids": [112], "read": true }),
            closed,
        )
        .await;
    world
        .refused(
            "create_draft",
            json!({ "reply_to_message_id": 112, "subject": "a", "text": "b" }),
            closed,
        )
        .await;
    assert!(world.asker.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_decides_about_every_attachment() {
    let world = world().await;
    let folder = world.downloads();
    let save = |id: i64| json!({ "message_id": id, "attachment_id": id, "folder": folder });
    let saved = || std::fs::read_dir(&folder).unwrap().count();

    let message = world
        .works("read_message", json!({ "message_id": 210 }))
        .await;
    let listed = &message["attachments"][0];
    assert_eq!(
        (&listed["id"], &listed["size"]),
        (&json!(210), &json!(300000))
    );

    // The user sees who asks for what, and where it would go.
    world
        .refused("save_attachment", save(210), "didn't allow it")
        .await;
    let question = world.asker.asked.lock().unwrap().pop().unwrap();
    assert_eq!(question.agent, "Test agent");
    assert_eq!(question.subject, "plans INBOX");
    assert_eq!(question.account, "me2@test.dev");
    let Wants::Save {
        file,
        sender,
        destination,
        ..
    } = question.wants
    else {
        panic!("it asks to save");
    };
    assert_eq!(file, "ab.pdf");
    assert_eq!(sender, "ana@example.com");
    assert_eq!(destination, folder.join("ab.pdf").to_str().unwrap());

    world.user(User::Ignores);
    world
        .refused("save_attachment", save(210), "didn't answer in time")
        .await;
    world.user(User::Unreachable);
    world
        .refused("save_attachment", save(210), "couldn't ask the user")
        .await;
    assert_eq!(saved(), 0);
    assert_eq!(*world.asker.withdrawn.lock().unwrap(), 3);

    world.user(User::Allows);
    let answer = world.works("save_attachment", save(210)).await;
    assert_eq!(answer["path"], folder.join("ab.pdf").to_str().unwrap());
    assert_eq!(
        std::fs::read(folder.join("ab.pdf")).unwrap(),
        vec![9; 300_000]
    );
    let answer = world.works("save_attachment", save(110)).await;
    assert_eq!(answer["path"], folder.join("ab (1).pdf").to_str().unwrap());

    // The sixth question within a minute isn't asked.
    let asked = world.asker.asked.lock().unwrap().len();
    world
        .refused("save_attachment", save(110), "Wait a minute")
        .await;
    assert_eq!(world.asker.asked.lock().unwrap().len(), asked);
    world
        .refused("save_attachment", save(310), "isn't available")
        .await;

    let log = world.core.agent_activity(20).await.unwrap();
    let outcomes = log
        .iter()
        .filter(|entry| entry.tool == "save_attachment")
        .map(|entry| entry.outcome)
        .collect::<Vec<_>>();
    use AgentOutcome::{Done, Failed, Refused};
    assert_eq!(
        outcomes,
        [Refused, Failed, Done, Done, Refused, Refused, Refused]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_changes_while_the_user_is_asked_counts() {
    // Long enough that no question here ends by itself.
    let world = Arc::new(world_asking_for(Duration::from_secs(60)).await);
    let folder = world.downloads();
    let save = json!({ "message_id": 210, "attachment_id": 210, "folder": folder });
    world.user(User::Ignores);
    let start = |save: Value| {
        let world = Arc::clone(&world);
        tokio::spawn(async move { world.call("save_attachment", save).await })
    };
    let answer = |allowed| {
        let waiting = world.asker.waiting.lock().unwrap().pop().unwrap();
        waiting.send(allowed).unwrap();
    };

    // The account closes before the yes.
    let call = start(save.clone());
    world.asker.shown.notified().await;
    // Meanwhile another file can't be asked for.
    world
        .refused("save_attachment", save.clone(), "asked about another file")
        .await;
    world.rights(2, |rights| rights.allowed = false).await;
    answer(true);
    let response = call.await.unwrap();
    assert!(response.is_error && response.text.contains("isn't available"));
    world.rights(2, |rights| rights.allowed = true).await;

    // A file by that name turns up: it stays as it is.
    let call = start(save.clone());
    world.asker.shown.notified().await;
    std::fs::write(folder.join("ab.pdf"), "mine").unwrap();
    answer(true);
    let response = call.await.unwrap();
    assert!(response.is_error, "{}", response.text);
    assert_eq!(std::fs::read(folder.join("ab.pdf")).unwrap(), b"mine");

    // The server is turned off.
    let call = start(save);
    world.asker.shown.notified().await;
    world.stop.send(true).unwrap();
    let response = call.await.unwrap();
    assert!(response.is_error && response.text.contains("turned agent access off"));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_attach_files_the_bridge_reads() {
    let world = world().await;
    let files = world.dir.path().join("files");
    std::fs::create_dir(&files).unwrap();
    let path = |name: &str| files.join(name).to_str().unwrap().to_owned();
    std::fs::write(path("one.txt"), "first").unwrap();
    std::fs::write(path("two.bin"), vec![5_u8; 200_000]).unwrap();
    // As large as a draft takes, which is far more than a connection holds.
    std::fs::File::create(path("full"))
        .unwrap()
        .set_len(rmail_core::MAX_DRAFT_ATTACHMENT_BYTES as u64)
        .unwrap();
    let with = |mut arguments: Value, names: &[&str]| {
        arguments["files"] = json!(names.iter().map(|name| path(name)).collect::<Vec<_>>());
        arguments
    };
    let contents = async |id: i64| {
        world
            .core
            .get_draft(id)
            .await
            .unwrap()
            .attachments
            .into_iter()
            .map(|file| (file.filename, std::fs::read(file.file_path).unwrap()))
            .collect::<Vec<_>>()
    };

    let saved = world
        .works("create_draft", with(draft(1), &["one.txt", "two.bin"]))
        .await;
    assert_eq!(saved["files"], json!(["one.txt", "two.bin"]));
    let id = saved["draft_id"].as_i64().unwrap();
    assert_eq!(
        contents(id).await,
        [
            ("one.txt".to_owned(), b"first".to_vec()),
            ("two.bin".to_owned(), vec![5; 200_000]),
        ]
    );
    world.no_uploads_left();

    // A change keeps the files, adds more, and takes named ones off.
    world
        .works("update_draft", json!({ "draft_id": id, "text": "Hello" }))
        .await;
    assert_eq!(contents(id).await.len(), 2);
    let mut change = with(json!({ "draft_id": id }), &["one.txt"]);
    change["remove_files"] = json!(["two.bin"]);
    let changed = world.works("update_draft", change).await;
    assert_eq!(changed["files"], json!(["one.txt", "one.txt"]));
    assert_eq!(contents(id).await[1].1, b"first");
    let missing = json!({ "draft_id": id, "remove_files": ["gone.txt"] });
    world
        .refused("update_draft", missing, "no file named gone.txt")
        .await;

    // Refused, the agent hears why, however much it was going to send, and
    // nothing is kept.
    world
        .refused(
            "create_draft",
            with(draft(2), &["full"]),
            "Writing drafts is off",
        )
        .await;
    let full = with(json!({ "draft_id": id }), &["full"]);
    world
        .refused("update_draft", full.clone(), "25 MB together")
        .await;
    let opened = world.core.open_draft(id).await.unwrap();
    world
        .refused("update_draft", full, "has this draft open")
        .await;
    drop(opened);
    world
        .refused(
            "create_draft",
            with(draft(1), &["missing"]),
            "can't be read",
        )
        .await;
    world
        .refused(
            "create_draft",
            with(draft(1), &["full", "one.txt"]),
            "25 MB together",
        )
        .await;
    world.no_uploads_left();
    // The most a draft takes does go through.
    world.works("create_draft", with(draft(1), &["full"])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_send_their_own_drafts_where_they_may() {
    let world = world().await;
    let created = async |account: i64| {
        let saved = world.works("create_draft", draft(account)).await;
        saved["draft_id"].as_i64().unwrap()
    };
    let send = |id: i64| json!({ "draft_id": id });

    // Preparing mail isn't sending it, nor the other way round.
    world
        .rights(2, |rights| rights.can_write_drafts = true)
        .await;
    let in_two = created(2).await;
    world
        .refused("send_draft", send(in_two), "Sending is off")
        .await;
    world
        .rights(1, |rights| rights.can_write_drafts = false)
        .await;
    world
        .refused("create_draft", draft(1), "Writing drafts is off")
        .await;
    world
        .rights(1, |rights| rights.can_write_drafts = true)
        .await;
    assert_eq!(world.sends().await, 0);

    let id = created(1).await;
    // Open in the user's composer, it stays there.
    let opened = world.core.open_draft(id).await.unwrap();
    world
        .refused("send_draft", send(id), "has this draft open")
        .await;
    drop(opened);
    world.works("send_draft", send(id)).await;
    assert_eq!(world.sends().await, 1);
    // Once is enough.
    world
        .refused("send_draft", send(id), "only their own drafts")
        .await;
    assert_eq!(world.sends().await, 1);

    // One without recipients, and one the user wrote.
    let empty = json!({ "account_id": 1, "subject": "a", "text": "b" });
    let empty = world.works("create_draft", empty).await["draft_id"].clone();
    world
        .refused("send_draft", json!({ "draft_id": empty }), "no recipients")
        .await;
    let theirs = created(1).await;
    let edited = world.core.get_draft(theirs).await.unwrap();
    let edited = rmail_core::models::SaveDraftArgs {
        draft_id: Some(theirs),
        ..edited
    };
    world.core.save_draft(edited).await.unwrap();
    world
        .refused("send_draft", send(theirs), "only their own drafts")
        .await;

    // Ten a minute, however many drafts there are.
    for _ in 0..9 {
        let id = created(1).await;
        world.works("send_draft", send(id)).await;
    }
    let id = created(1).await;
    world
        .refused("send_draft", send(id), "10 messages a minute")
        .await;
    assert_eq!(world.sends().await, 10);
    let log = world.core.agent_activity(50).await.unwrap();
    let sent = log
        .iter()
        .filter(|entry| entry.tool == "send_draft" && entry.outcome == AgentOutcome::Done)
        .count();
    assert_eq!(sent, 10);
}

/// A draft in account 1 to two people, with a file of the agent's.
async fn draft_with_file(world: &World) -> i64 {
    let path = world.dir.path().join("secret\u{202E}.txt");
    std::fs::write(&path, "first").unwrap();
    let mut draft = draft(1);
    draft["bcc"] = json!(["Eve <eve@example.com>"]);
    draft["files"] = json!([path]);
    let saved = world.works("create_draft", draft).await;
    saved["draft_id"].as_i64().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_with_files_goes_out_only_if_the_user_allows_it() {
    let world = world().await;
    let id = draft_with_file(&world).await;
    let send = json!({ "draft_id": id });

    // The user sees who asks, every file and everyone who gets them.
    world
        .refused("send_draft", send.clone(), "didn't allow it")
        .await;
    let question = world.asker.asked.lock().unwrap().pop().unwrap();
    assert_eq!(question.agent, "Test agent");
    assert_eq!(question.subject, "Plans");
    assert_eq!(question.account, "me1@test.dev");
    assert_eq!(
        question.wants,
        Wants::Send {
            recipients: vec!["alex@example.com".into(), "Eve <eve@example.com>".into()],
            files: vec!["secret.txt (5 bytes)".into()],
        }
    );
    world.user(User::Ignores);
    world
        .refused("send_draft", send.clone(), "didn't answer in time")
        .await;
    world.user(User::Unreachable);
    world
        .refused("send_draft", send.clone(), "couldn't ask the user")
        .await;
    assert_eq!(world.sends().await, 0);
    assert_eq!(*world.asker.withdrawn.lock().unwrap(), 3);

    world.user(User::Allows);
    world.works("send_draft", send).await;
    assert_eq!(world.sends().await, 1);

    // Without files nobody is asked, and nobody is where sending is off.
    world.asker.asked.lock().unwrap().clear();
    let plain = world.works("create_draft", draft(1)).await["draft_id"].clone();
    world
        .works("send_draft", json!({ "draft_id": plain }))
        .await;
    let id = draft_with_file(&world).await;
    world.rights(1, |rights| rights.can_send = false).await;
    world
        .refused("send_draft", json!({ "draft_id": id }), "Sending is off")
        .await;
    assert!(world.asker.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recipient_s_address_hides_nothing_from_the_user() {
    let world = world().await;
    let id = draft_with_file(&world).await;
    let hidden = json!({ "draft_id": id, "to": ["Pay\u{200B}roll <pay\u{200B}roll@example.com>"], "bcc": [] });
    world.works("update_draft", hidden).await;
    world
        .refused("send_draft", json!({ "draft_id": id }), "didn't allow it")
        .await;
    let question = world.asker.asked.lock().unwrap().pop().unwrap();
    let Wants::Send { recipients, .. } = question.wants else {
        panic!("not a question about sending");
    };
    assert_eq!(recipients, ["Payroll <pay\\u{200b}roll@example.com>"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_asked_about_a_message_over_the_limit() {
    let world = world().await;
    let with_file = draft_with_file(&world).await;
    // A no isn't a message sent.
    world
        .refused(
            "send_draft",
            json!({ "draft_id": with_file }),
            "didn't allow it",
        )
        .await;
    world.asker.asked.lock().unwrap().clear();
    for _ in 0..10 {
        let id = world.works("create_draft", draft(1)).await["draft_id"].clone();
        world.works("send_draft", json!({ "draft_id": id })).await;
    }
    world.user(User::Allows);
    world
        .refused(
            "send_draft",
            json!({ "draft_id": with_file }),
            "10 messages a minute",
        )
        .await;
    assert!(world.asker.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_the_user_was_shown_goes_out() {
    // Long enough that no question here ends by itself.
    let world = Arc::new(world_asking_for(Duration::from_secs(60)).await);
    world.user(User::Ignores);
    let id = draft_with_file(&world).await;
    let start = || {
        let world = Arc::clone(&world);
        tokio::spawn(async move { world.call("send_draft", json!({ "draft_id": id })).await })
    };
    let allow = || {
        let waiting = world.asker.waiting.lock().unwrap().pop().unwrap();
        waiting.send(true).unwrap();
    };
    let refused = async |call: tokio::task::JoinHandle<Response>, why: &str| {
        let response = call.await.unwrap();
        assert!(response.is_error, "{}", response.text);
        assert!(response.text.contains(why), "{}", response.text);
        assert_eq!(world.sends().await, 0);
    };

    // The agent adds someone while the user reads the question.
    let call = start();
    world.asker.shown.notified().await;
    let change = json!({ "draft_id": id, "to": ["alex@example.com", "mallory@example.com"] });
    world.works("update_draft", change).await;
    allow();
    refused(call, "changed while the user was asked").await;

    // Or another file.
    let call = start();
    world.asker.shown.notified().await;
    let more = world.dir.path().join("more.txt");
    std::fs::write(&more, "second").unwrap();
    let change = json!({ "draft_id": id, "files": [more] });
    world.works("update_draft", change).await;
    allow();
    refused(call, "changed while the user was asked").await;

    // The user opens the draft to look at it, which nothing holds up.
    let call = start();
    world.asker.shown.notified().await;
    let opened = tokio::time::timeout(Duration::from_secs(5), world.core.open_draft(id))
        .await
        .expect("the question doesn't hold the draft")
        .unwrap();
    allow();
    refused(call, "has this draft open").await;
    drop(opened);

    // Closed again without a change, it still isn't sent.
    let call = start();
    world.asker.shown.notified().await;
    drop(world.core.open_draft(id).await.unwrap());
    allow();
    refused(call, "opened the draft while they were asked").await;

    // The agent goes away: the question does too, and a late yes is nothing.
    let withdrawn = || *world.asker.withdrawn.lock().unwrap();
    let before = withdrawn();
    let call = start();
    world.asker.shown.notified().await;
    call.abort();
    for _ in 0..200 {
        if withdrawn() > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(withdrawn(), before + 1);
    let late = world.asker.waiting.lock().unwrap().pop().unwrap();
    assert!(late.send(true).is_err());
    assert_eq!(world.sends().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_counts_for_nothing_once_sending_is_off() {
    // Long enough that no question here ends by itself.
    let world = Arc::new(world_asking_for(Duration::from_secs(60)).await);
    world.user(User::Ignores);
    let id = draft_with_file(&world).await;
    let start = || {
        let world = Arc::clone(&world);
        tokio::spawn(async move { world.call("send_draft", json!({ "draft_id": id })).await })
    };
    let refused = async |call: tokio::task::JoinHandle<Response>, why: &str| {
        let response = call.await.unwrap();
        assert!(response.is_error, "{}", response.text);
        assert!(response.text.contains(why), "{}", response.text);
        assert_eq!(world.sends().await, 0);
    };

    // Sending is taken away before the yes.
    let call = start();
    world.asker.shown.notified().await;
    world.rights(1, |rights| rights.can_send = false).await;
    let answer = world.asker.waiting.lock().unwrap().pop().unwrap();
    answer.send(true).unwrap();
    refused(call, "Sending is off").await;
    world.rights(1, |rights| rights.can_send = true).await;

    // The server is turned off.
    let call = start();
    world.asker.shown.notified().await;
    world.stop.send(true).unwrap();
    refused(call, "turned agent access off").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_the_server_off_and_on_keeps_every_choice() {
    let world = world().await;
    world
        .core
        .update_agent_access(|access| {
            access.hidden_folders = vec![111];
            access.accounts.get_mut(&2).unwrap().hides_trash = true;
        })
        .await
        .unwrap();
    let access = async || world.core.get_settings().await.unwrap().agent_access;
    let before = access().await;
    let switch = async |on: bool| {
        world
            .core
            .update_agent_access(move |access| access.enabled = on)
            .await
            .unwrap();
    };
    switch(false).await;
    world
        .refused("list_accounts", json!({}), "Agent access is off")
        .await;
    world
        .refused(
            "mark_messages",
            json!({ "message_ids": [110], "read": true }),
            "is off",
        )
        .await;
    switch(true).await;
    assert_eq!(access().await, before);
    world.works("list_accounts", json!({})).await;

    // The endpoint goes with the server, and comes back with it.
    let profile = tempfile::tempdir().unwrap();
    let start = || {
        super::server::AgentServer::start(
            &tokio::runtime::Handle::current(),
            profile.path(),
            Arc::clone(&world.core),
            Arc::clone(&world.asker) as Arc<dyn Asker>,
        )
        .unwrap()
    };
    let reach = async || {
        Call::prepare("a".into(), "list_accounts".into(), Default::default())
            .unwrap()
            .forward(profile.path())
            .await
    };
    let server = start();
    assert!(!reach().await.is_error);
    drop(server);
    for _ in 0..100 {
        if reach().await.is_error {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(reach().await.text.contains("rmail isn't running"));
    let _server = start();
    assert!(!reach().await.is_error);
}
