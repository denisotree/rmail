//! The workspace `.env` supplies the desktop Google keys to the build. The
//! parser lives in `build_env.rs`, which `build.rs` also includes: Cargo
//! never runs tests inside a build script.

#[path = "../build_env.rs"]
mod build_env;

use build_env::{DESKTOP_OAUTH_ENV, parse_env, pick};
use std::collections::HashMap;

#[test]
fn env_file_supplies_desktop_google_keys() {
    let values = parse_env(
        r#"
            # Local app registration.

            export RMAIL_GOOGLE_DESKTOP_CLIENT_ID="id.example"
            RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET='secret.example'
            RMAIL_GOOGLE_ANDROID_CLIENT_ID=android.example
            UNRELATED=value
            RMAIL_GOOGLE_DESKTOP_CLIENT_ID_EXTRA=nope
        "#,
    );
    let mut keys: Vec<_> = values.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, DESKTOP_OAUTH_ENV);
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_ID"], "id.example");
    assert_eq!(
        values["RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"],
        "secret.example"
    );
}

#[test]
fn env_file_skips_empty_values_and_keeps_plain_ones() {
    let values = parse_env(
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=\nRMAIL_GOOGLE_DESKTOP_CLIENT_SECRET=  plain  \n",
    );
    assert!(!values.contains_key("RMAIL_GOOGLE_DESKTOP_CLIENT_ID"));
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"], "plain");
}

#[test]
fn real_environment_beats_the_env_file() {
    let file = HashMap::from([(
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID".to_owned(),
        "file".to_owned(),
    )]);
    let key = "RMAIL_GOOGLE_DESKTOP_CLIENT_ID";
    assert_eq!(
        pick(key, Some("real".into()), &file).as_deref(),
        Some("real")
    );
    // A blank variable counts as unset.
    assert_eq!(pick(key, Some("  ".into()), &file).as_deref(), Some("file"));
    assert_eq!(pick(key, None, &file).as_deref(), Some("file"));
    assert_eq!(
        pick("RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET", None, &file),
        None
    );
}

#[test]
fn env_file_drops_an_unquoted_trailing_comment_only() {
    let values = parse_env(
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=id.example # my desktop client\n\
         RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET=a#b\n",
    );
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_ID"], "id.example");
    // No whitespace before the `#`: part of the value.
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"], "a#b");

    let values = parse_env(
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=\"id #1\" # note\n\
         RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET='s #2'\n",
    );
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_ID"], "id #1");
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"], "s #2");
}

#[test]
fn env_file_reads_a_comment_at_the_start_of_a_value_as_empty() {
    // As in a shell or dotenv: a `#` that starts the value starts a comment,
    // so the key is unset rather than set to the comment.
    for line in [
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID= # note",
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=#x",
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=\t# note",
    ] {
        assert!(parse_env(line).is_empty(), "{line:?}");
    }
    // Quoted, or inside a word, the `#` is part of the value.
    let values = parse_env(
        "RMAIL_GOOGLE_DESKTOP_CLIENT_ID=\"#x\"\nRMAIL_GOOGLE_DESKTOP_CLIENT_SECRET=a#b\n",
    );
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_ID"], "#x");
    assert_eq!(values["RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"], "a#b");
}
