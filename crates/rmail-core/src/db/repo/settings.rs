use crate::error::Result;
use crate::models::Settings;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub fn get(conn: &Connection) -> Result<Settings> {
    let json: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'settings'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match json {
        Some(json) => Ok(serde_json::from_str(&json)?),
        None => Ok(Settings::default()),
    }
}

pub fn set(conn: &Connection, settings: &Settings) -> Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES ('settings', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![serde_json::to_string(settings)?],
    )?;
    Ok(())
}

/// Gives each account the rights agents had in it when one switch counted for
/// every account. Agents get nothing they didn't have: Spam closes, Trash
/// stays hidden where it was, and asking to send, which the user answered
/// each time, doesn't become sending. Where agents were never set up, every
/// account starts closed.
pub(crate) fn convert_agent_access(conn: &Connection) -> Result<()> {
    let json: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'settings' AND json_valid(value)",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(mut settings) = json
        .and_then(|json| serde_json::from_str::<Value>(&json).ok())
        .filter(|settings| settings["agentAccess"].is_object())
    else {
        return Ok(());
    };
    let old = settings["agentAccess"].clone();
    let on = |name: &str| old[name].as_bool().unwrap_or(false);
    let ids = |name: &str| -> Vec<i64> {
        old[name]
            .as_array()
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default()
    };
    let hidden_accounts = ids("hiddenAccounts");
    let shown_folders = ids("shownFolders");
    let mut hidden_folders = ids("hiddenFolders");
    let set_up = on("enabled")
        || [
            "canWriteDrafts",
            "canMark",
            "canMove",
            "canLabel",
            "canSend",
        ]
        .into_iter()
        .any(on)
        || !(hidden_accounts.is_empty() && shown_folders.is_empty() && hidden_folders.is_empty());
    let mut accounts = serde_json::Map::new();
    if set_up {
        let trash = conn
            .prepare("SELECT id, account_id FROM folders WHERE role = ?1 ORDER BY id")?
            .query_map([crate::models::roles::TRASH], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut statement = conn.prepare("SELECT id FROM accounts ORDER BY id")?;
        for id in statement.query_map([], |row| row.get::<_, i64>(0))? {
            let id = id?;
            let shows_trash = trash
                .iter()
                .any(|(folder, account)| *account == id && shown_folders.contains(folder));
            // An account hidden before is listed too, closed, so its Trash
            // stays closed when the user allows it.
            let shown = !hidden_accounts.contains(&id);
            accounts.insert(
                id.to_string(),
                json!({
                    "allowed": shown,
                    "canWriteDrafts": shown && on("canWriteDrafts"),
                    "canSend": false,
                    "canMark": shown && on("canMark"),
                    "canMove": shown && on("canMove"),
                    "canLabel": shown && on("canLabel"),
                    "hidesTrash": !shows_trash,
                }),
            );
        }
        // An account that showed one of its Trash folders keeps the others
        // hidden.
        for (folder, _) in trash {
            if !shown_folders.contains(&folder) && !hidden_folders.contains(&folder) {
                hidden_folders.push(folder);
            }
        }
    }
    settings["agentAccess"] = json!({
        "enabled": on("enabled"),
        "accounts": accounts,
        "hiddenFolders": hidden_folders,
        "canReadCalendar": set_up,
        "canReadContacts": set_up,
    });
    conn.execute(
        "UPDATE app_settings SET value = ?1 WHERE key = 'settings'",
        params![serde_json::to_string(&settings)?],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil;
    use crate::models::MarkRead;

    #[test]
    fn defaults_when_unset_and_roundtrip() {
        let c = testutil::conn();
        let d = get(&c).unwrap();
        assert!(d.notifications_enabled);
        assert_eq!(d.sync_interval_minutes, 5);
        assert!(d.auto_advance);
        assert!(d.auto_labels_enabled);
        assert_eq!(d.mark_read, MarkRead::Immediately);
        assert!(!d.load_remote_images);
        assert!(!d.monochrome_sidebar_icons);
        assert!(d.show_avatars);
        assert!(d.group_mail_by_date);
        assert!(d.show_tabs);
        assert!(d.conversation_view);
        assert!(d.collect_outgoing_contacts);
        assert!(!d.collect_incoming_contacts);
        assert!(!d.contact_suggest_all_accounts);
        assert!(d.suggest_learned_contacts);
        assert!(d.spelling_enabled);
        assert_eq!(d.spelling_languages, None);
        assert_eq!(d.workspace_layout, "default");
        assert_eq!(d.compose_font, "default");
        assert_eq!(d.compose_text_size, "normal");
        assert_eq!(d.calendar_week_start, "monday");
        assert_eq!(d.theme_preset, "everforest");
        assert_eq!(
            d.message_appearance,
            crate::models::MessageAppearance::System
        );
        assert_eq!(d.custom_theme.light_primary, "#0969DA");
        assert!(d.mail_profiles.is_empty());
        assert!(d.active_mail_profile.is_none());
        assert!(!d.show_account_badges);
        assert!(d.download_directory.is_empty());

        let mut s = d.clone();
        s.theme = "carbon".into();
        s.message_appearance = crate::models::MessageAppearance::Light;
        s.calendar_week_start = "sunday".into();
        s.notifications_enabled = false;
        s.monochrome_sidebar_icons = true;
        s.show_avatars = false;
        s.group_mail_by_date = false;
        s.show_tabs = false;
        s.conversation_view = false;
        s.workspace_layout = "minimal".into();
        s.contact_suggest_all_accounts = true;
        s.theme_preset = "teal".into();
        s.download_directory = "/srv/downloads".into();
        s.custom_theme.light_primary = "#006B7A".into();
        s.signature_list.push(crate::models::Signature {
            id: "a".into(),
            account_id: 1,
            name: "Work".into(),
            html: "<b>Dean</b>".into(),
        });
        s.signature_defaults.insert(
            "1".into(),
            crate::models::SignatureDefaults {
                new_id: Some("a".into()),
                reply_id: None,
            },
        );
        s.ai_automation_rules.push(crate::models::AiAutomationRule {
            id: "invoice".into(),
            name: "Invoices".into(),
            source_prompt: "For vendor invoices, move to Important".into(),
            instruction: "It is a vendor invoice".into(),
            enabled: true,
            actions: vec![crate::models::AiAutomationAction {
                kind: "route_to".into(),
                value: "important".into(),
            }],
        });
        s.mail_profiles.push(crate::models::MailProfile {
            id: "work".into(),
            name: "Work".into(),
            color: "#3B82F6".into(),
            account_ids: vec![1, 2],
        });
        s.active_mail_profile = Some("work".into());
        s.spelling_enabled = false;
        s.spelling_languages = Some(vec!["en_GB".into(), "de_DE".into()]);
        set(&c, &s).unwrap();

        let back = get(&c).unwrap();
        assert_eq!(back.theme, "carbon");
        assert_eq!(
            back.message_appearance,
            crate::models::MessageAppearance::Light
        );
        assert_eq!(back.calendar_week_start, "sunday");
        assert!(!back.notifications_enabled);
        assert!(back.monochrome_sidebar_icons);
        assert!(!back.show_avatars);
        assert!(!back.group_mail_by_date);
        assert!(!back.show_tabs);
        assert!(!back.conversation_view);
        assert!(back.contact_suggest_all_accounts);
        assert_eq!(back.workspace_layout, "minimal");
        assert_eq!(back.theme_preset, "teal");
        assert_eq!(back.download_directory, "/srv/downloads");
        assert_eq!(back.custom_theme.light_primary, "#006B7A");
        assert_eq!(back.signature_list.len(), 1);
        assert_eq!(back.signature_list[0].html, "<b>Dean</b>");
        assert_eq!(back.ai_automation_rules, s.ai_automation_rules);
        assert_eq!(back.mail_profiles, s.mail_profiles);
        assert_eq!(back.active_mail_profile.as_deref(), Some("work"));
        assert!(!back.spelling_enabled);
        assert_eq!(back.spelling_languages, s.spelling_languages);
        assert_eq!(
            back.signature_defaults
                .get("1")
                .and_then(|d| d.new_id.as_deref()),
            Some("a")
        );
    }

    /// `agentAccess` as an earlier version stored it, converted.
    fn converted(conn: &Connection, old: serde_json::Value) -> crate::models::AgentAccess {
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [json!({ "theme": "carbon", "undoSendSeconds": 10, "agentAccess": old }).to_string()],
        )
        .unwrap();
        convert_agent_access(conn).unwrap();
        let settings = get(conn).unwrap();
        assert_eq!(settings.theme, "carbon", "other settings stay");
        settings.agent_access
    }

    #[test]
    fn agents_get_no_more_than_they_had_when_rights_go_to_accounts() {
        use crate::models::{AgentAccess, AgentAccountAccess};
        let conn = testutil::conn();
        testutil::seed_account(&conn);
        conn.execute_batch(
            "INSERT INTO accounts (id, email, provider, auth_kind, username, incoming_host,
                incoming_port, smtp_host, smtp_port, created_at, mail_protocol, settings_json)
                VALUES (2, 'two@test.dev', 'generic', 'password', 'me', 'h', 993, 'h', 587, 0, 'imap', '{}');
             INSERT INTO accounts (id, email, provider, auth_kind, username, incoming_host,
                incoming_port, smtp_host, smtp_port, created_at, mail_protocol, settings_json)
                VALUES (3, 'three@test.dev', 'generic', 'password', 'me', 'h', 993, 'h', 587, 0, 'imap', '{}');
             INSERT INTO folders (id, account_id, path, role) VALUES
                (10, 1, 'Spam', 'spam'), (11, 1, 'Trash', 'trash'), (12, 1, 'Private', NULL),
                (20, 2, 'Spam', 'spam'), (21, 2, 'Trash', 'trash'),
                (31, 3, 'Trash', 'trash');",
        )
        .unwrap();
        let folders = || crate::db::repo::folders::list(&conn, None).unwrap();
        let shown = |access: &AgentAccess| {
            folders()
                .iter()
                .filter(|folder| folder.id >= 10)
                .filter(|folder| {
                    access.shows_folder(&crate::models::FolderInfo {
                        id: folder.id,
                        account_id: folder.account_id,
                        parent_id: None,
                        display_name: String::new(),
                        is_jmap: false,
                        path: String::new(),
                        delimiter: None,
                        role: folder.role.clone(),
                        selectable: true,
                        can_create_children: true,
                        can_rename: true,
                        can_delete: true,
                    })
                })
                .map(|folder| folder.id)
                .collect::<Vec<_>>()
        };

        // Never set up: every account starts closed.
        let access = converted(&conn, json!({ "enabled": false }));
        assert_eq!(access, AgentAccess::default());

        // Account 1 shows Spam and Trash and hides a folder, 2 is as it
        // came, and 3 is hidden.
        let mut access = converted(
            &conn,
            json!({
                "enabled": true,
                "hiddenAccounts": [3],
                "hiddenFolders": [12],
                "shownFolders": [10, 11],
                "canWriteDrafts": true,
                "canMark": true,
                "canMove": false,
                "canLabel": true,
                "canSend": true,
            }),
        );
        assert!(access.enabled && access.can_read_calendar && access.can_read_contacts);
        let rights = AgentAccountAccess {
            allowed: true,
            can_write_drafts: true,
            can_send: false,
            can_mark: true,
            can_move: false,
            can_label: true,
            hides_trash: false,
        };
        assert_eq!(access.account(1), rights);
        assert_eq!(
            access.account(2),
            AgentAccountAccess {
                hides_trash: true,
                ..rights
            }
        );
        assert_eq!(access.account(3), AgentAccountAccess::default());
        assert_eq!(shown(&access), [11], "Spam closed, even where it was shown");

        // A Trash that turns up later stays closed where Trash was, and an
        // account hidden before keeps it closed once allowed.
        conn.execute_batch(
            "INSERT INTO folders (id, account_id, path, role) VALUES (22, 2, 'Bin', 'trash');",
        )
        .unwrap();
        access.accounts.get_mut(&3).unwrap().allowed = true;
        assert_eq!(shown(&access), [11]);
        // An account added since is closed, and shows its Trash once allowed.
        assert!(!access.shows_account(4));

        // Switched off with choices made, the choices are kept.
        let access = converted(
            &conn,
            json!({ "enabled": false, "hiddenAccounts": [1], "canMove": true }),
        );
        assert!(!access.enabled && !access.shows_account(2));
        assert!(!access.accounts[&1].allowed && !access.accounts[&1].can_move);
        assert!(access.accounts[&2].allowed && access.accounts[&2].can_move);
    }

    /// Installs with no stored settings, and a reset, start on Everforest; a
    /// stored choice, Classic included, is read back as it was.
    #[test]
    fn fresh_and_reset_installs_start_on_everforest() {
        let c = testutil::conn();
        assert_eq!(get(&c).unwrap().theme_preset, "everforest");
        assert_eq!(Settings::default().theme_preset, "everforest");

        let mut s = get(&c).unwrap();
        s.theme_preset = "default".into();
        set(&c, &s).unwrap();
        assert_eq!(get(&c).unwrap().theme_preset, "default");

        c.execute("DELETE FROM app_settings", []).unwrap();
        assert_eq!(get(&c).unwrap().theme_preset, "everforest");
    }

    /// Only the known palettes are used; anything else is Everforest.
    #[test]
    fn unknown_theme_presets_are_everforest() {
        for known in ["everforest", "default", "teal", "green", "purple", "custom"] {
            assert_eq!(crate::models::normalize_theme_preset(known), known);
        }
        for unknown in ["", "Everforest", "solarized", "carbon"] {
            assert_eq!(crate::models::normalize_theme_preset(unknown), "everforest");
        }
    }

    /// Blobs written before new fields existed must deserialize with defaults.
    #[test]
    fn old_blob_gets_field_defaults() {
        let c = testutil::conn();
        c.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings',
             '{\"theme\":\"snow\",\"undoSendSeconds\":20,\"loadRemoteImages\":true}')",
            [],
        )
        .unwrap();
        let s = get(&c).unwrap();
        assert_eq!(s.theme, "snow");
        assert_eq!(s.undo_send_seconds, 20);
        assert_eq!(s.compose_font, "default");
        assert_eq!(s.compose_text_size, "normal");
        assert!(s.load_remote_images);
        assert_eq!(s.mark_read, MarkRead::Immediately);
        assert!(!s.monochrome_sidebar_icons);
        assert!(s.show_avatars);
        assert!(s.group_mail_by_date);
        assert!(s.show_tabs);
        assert!(s.conversation_view);
        assert!(s.collect_outgoing_contacts);
        assert!(!s.collect_incoming_contacts);
        assert!(!s.contact_suggest_all_accounts);
        assert!(s.suggest_learned_contacts);
        assert!(s.spelling_enabled);
        assert_eq!(s.spelling_languages, None);
        assert_eq!(s.workspace_layout, "default");
        assert_eq!(s.calendar_week_start, "monday");
        // Every rmail install stores a palette, so a blob without one starts
        // on Everforest like a fresh install.
        assert_eq!(s.theme_preset, "everforest");
        assert_eq!(s.custom_theme, crate::models::CustomTheme::default());
        assert!(s.notifications_enabled);
        assert_eq!(s.sync_interval_minutes, 5);
        assert!(s.auto_advance);
        assert!(s.auto_labels_enabled);
        assert!(s.ai_automation_rules.is_empty());
        assert!(s.mail_profiles.is_empty());
        assert!(s.active_mail_profile.is_none());
        assert!(!s.show_account_badges);
        assert!(s.download_directory.is_empty());
        assert!(!s.ai.ready());
    }

    #[test]
    fn malformed_settings_are_reported_instead_of_silently_reset() {
        let c = testutil::conn();
        c.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings', '{not-json')",
            [],
        )
        .unwrap();

        assert!(get(&c).is_err());
    }
}
