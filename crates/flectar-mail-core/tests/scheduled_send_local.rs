//! Send later stays on this device: a fresh profile migrates to the latest
//! schema, a scheduled draft moves through `reschedule_send` and stops through
//! `cancel_scheduled_send`, and no send is left in the queue. The account's
//! servers are unreachable, so nothing is ever sent.

use flectar_mail_core::Core;
use flectar_mail_core::config::Paths;
use flectar_mail_core::db::{Db, migrations, repo};
use flectar_mail_core::models::*;

/// A localhost port with nothing listening.
fn dead_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

async fn seed(db: &Db, port: u16) -> i64 {
    db.write(move |conn| {
        let account_id = repo::accounts::insert(
            conn,
            &repo::accounts::NewAccount {
                email: "later@example.com",
                display_name: Some("Later User"),
                avatar_url: None,
                provider: Provider::Generic,
                auth_kind: AuthKind::Password,
                mail_protocol: MailProtocol::Imap,
                username: "later",
                jmap_url: "",
                jmap_account_id: None,
                incoming_host: "127.0.0.1",
                incoming_port: port,
                smtp_host: "127.0.0.1",
                smtp_port: port,
            },
            &AccountSettings::new(MailConnectionSettings::new(
                ConnectionSecurity::Tls,
                ConnectionSecurity::Tls,
            )),
        )?;
        for (path, role) in [
            ("INBOX", roles::INBOX),
            ("Sent", roles::SENT),
            ("Drafts", roles::DRAFTS),
        ] {
            repo::folders::upsert(conn, account_id, path, None, Some(role))?;
        }
        Ok(account_id)
    })
    .await
    .expect("seed")
}

/// Sends still waiting in the queue: pending or in flight.
async fn queued_sends(core: &Core) -> i64 {
    core.db
        .read(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM pending_actions
                 WHERE kind = 'send' AND state IN ('pending', 'inflight')",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn reschedule_and_cancel_without_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::for_tests(tmp.path());
    paths.ensure().unwrap();
    let db = Db::open(&paths.db_file()).unwrap();
    let version: i64 = db
        .read(|conn| Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?))
        .await
        .unwrap();
    assert_eq!(
        version,
        migrations::LATEST_VERSION,
        "a fresh profile migrates"
    );
    let account_id = seed(&db, dead_port()).await;
    let core = Core::start(Paths::for_tests(tmp.path())).await.unwrap();

    let draft_id = core
        .save_draft(SaveDraftArgs {
            draft_id: None,
            account_id,
            from: None,
            to: vec![Address {
                name: Some("Alice Chen".into()),
                email: "alice@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Monday plans".into(),
            body_text: "See you on Monday.".into(),
            body_html: None,
            mode: "new".into(),
            in_reply_to_message_id: None,
            in_reply_to_header: None,
            attachments: vec![],
            request_read_receipt: false,
            importance: Default::default(),
        })
        .await
        .expect("save draft");
    let queued = core
        .queue_send(QueueSendArgs {
            draft_id,
            send_at: Some(now_ms() + 3_600_000),
            remind_at: None,
        })
        .await
        .expect("schedule");
    assert_eq!(queued_sends(&core).await, 1);

    let tomorrow = now_ms() + 86_400_000;
    core.reschedule_send(draft_id, tomorrow)
        .await
        .expect("reschedule");
    let scheduled = core.scheduled_sends().await.unwrap();
    assert_eq!(scheduled.len(), 1, "rescheduling moves the one send");
    assert_eq!(scheduled[0].action_id, queued.action_id);
    assert_eq!(scheduled[0].draft_id, draft_id);
    assert_eq!(scheduled[0].send_at, tomorrow);
    assert_eq!(queued_sends(&core).await, 1);

    assert_eq!(
        core.cancel_scheduled_send(draft_id).await.unwrap(),
        CancelledSend::Cancelled
    );
    assert!(core.scheduled_sends().await.unwrap().is_empty());
    assert_eq!(queued_sends(&core).await, 0, "the send queue is empty");
    assert_eq!(
        core.cancel_scheduled_send(draft_id).await.unwrap(),
        CancelledSend::NotScheduled,
        "nothing waits for a second try"
    );
}
