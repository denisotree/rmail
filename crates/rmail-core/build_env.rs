//! The workspace `.env` file, read by `build.rs`. A separate file so that
//! `tests/env_file.rs` can compile the same code: Cargo never runs tests
//! inside a build script.

use std::collections::HashMap;

pub const DESKTOP_OAUTH_ENV: [&str; 2] = [
    "RMAIL_GOOGLE_DESKTOP_CLIENT_ID",
    "RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET",
];

/// The desktop OAuth keys in `contents`, as `KEY=value` or
/// `export KEY=value`, with optional single or double quotes. Other keys,
/// comments, blank lines and empty values are skipped.
pub fn parse_env(contents: &str) -> HashMap<String, String> {
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            if !DESKTOP_OAUTH_ENV.contains(&key) {
                return None;
            }
            let value = unquote(value.trim());
            (!value.is_empty()).then(|| (key.to_owned(), value.to_owned()))
        })
        .collect()
}

/// A quoted value up to its closing quote (anything after it, such as a
/// comment, is dropped); an unquoted one up to a `#` that starts it or follows whitespace.
fn unquote(value: &str) -> &str {
    if let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        if let Some(end) = value[1..].find(quote) {
            return &value[1..=end];
        }
        return value;
    }
    let comment = value
        .char_indices()
        .find(|&(i, c)| c == '#' && (i == 0 || value[..i].ends_with(char::is_whitespace)));
    comment.map_or(value, |(i, _)| value[..i].trim_end())
}

/// The value for `key`: the real environment variable when it is not blank,
/// else the `.env` file's.
pub fn pick(key: &str, real: Option<String>, file: &HashMap<String, String>) -> Option<String> {
    real.filter(|value| !value.trim().is_empty())
        .or_else(|| file.get(key).cloned())
}
