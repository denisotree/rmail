use crate::error::{CoreError, Result};
use crate::models::Provider;

/// Whether new accounts can sign in with Google. Off while Google hasn't
/// verified the app; `true` brings back the buttons, the app-key settings and
/// Google accounts in imports and restored backups. Gmail connects over IMAP
/// with an app password meanwhile, and accounts already signed in with Google
/// keep working.
/// See docs/google-oauth-setup.md.
pub const GOOGLE_SIGN_IN: bool = false;

/// Incremental-consent scope for Google Calendar (CalDAV access). Not in
/// the default GOOGLE scopes: mail-only accounts should not be asked for it.
pub const GOOGLE_CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar";

/// Incremental-consent scope for Google Drive, to send large files by link. It reaches only
/// files the app made, and Google counts it as non-sensitive.
pub const GOOGLE_DRIVE_FILE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// Changing Gmail settings such as the vacation responder, for automatic
/// replies (#239). Reading them needs only the mail scope.
pub const GMAIL_SETTINGS_SCOPE: &str = "https://www.googleapis.com/auth/gmail.settings.basic";

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

pub struct OAuthProviderConfig {
    pub auth_url: &'static str,
    pub token_url: &'static str,
    pub scopes: &'static [&'static str],
    /// Build-time environment variable names for the bundled desktop app.
    pub client_id_env: &'static str,
    pub client_secret_env: &'static str,
}

pub const GOOGLE: OAuthProviderConfig = OAuthProviderConfig {
    auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
    token_url: "https://oauth2.googleapis.com/token",
    // Gmail's permanent-delete endpoint requires the full mail scope. Existing
    // gmail.modify grants must be reauthorized before deletion can succeed.
    scopes: &["https://mail.google.com/", "openid", "email", "profile"],
    client_id_env: "RMAIL_GOOGLE_DESKTOP_CLIENT_ID",
    client_secret_env: "RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET",
};

pub fn for_provider(p: Provider) -> Option<&'static OAuthProviderConfig> {
    match p {
        Provider::Gmail => Some(&GOOGLE),
        Provider::Generic => None,
    }
}

/// Validate local syntax, not the existence or consent status of a provider
/// registration.
pub fn validate_client_id(provider: Provider, client_id: &str) -> Result<()> {
    let id = client_id.trim();
    let valid = match provider {
        // Google client IDs are opaque. Reject our former build placeholder
        // without imposing an undocumented format on existing registrations.
        Provider::Gmail => {
            !id.is_empty()
                && !id.eq_ignore_ascii_case("test.apps.googleusercontent.com")
                && !id.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        }
        Provider::Generic => false,
    };
    if valid {
        Ok(())
    } else {
        Err(CoreError::Auth(match provider {
            Provider::Gmail => "Enter your Google OAuth client ID in Sign-in settings; a test placeholder cannot be used for sign-in.".into(),
            Provider::Generic => "provider does not use oauth".into(),
        }))
    }
}

pub(crate) fn validate_custom_client_id(provider: Provider, client_id: &str) -> Result<()> {
    if client_id.trim().is_empty() {
        // Clearing a custom registration restores the bundled default.
        Ok(())
    } else {
        validate_client_id(provider, client_id)
    }
}

fn checked_credentials(
    provider: Provider,
    client_id: &str,
    client_secret: Option<&str>,
) -> Result<(String, Option<String>)> {
    validate_client_id(provider, client_id)?;
    let secret = client_secret
        .filter(|_| provider == Provider::Gmail)
        .map(str::trim)
        .filter(|secret| !secret.is_empty())
        .map(str::to_owned);
    Ok((client_id.trim().to_owned(), secret))
}

/// Client credentials the user entered in Settings. Refreshed on startup and
/// whenever settings change. An explicit user registration overrides the app
/// registration bundled by the build.
type ConfiguredCredentials = HashMap<Provider, (String, Option<String>)>;

fn configured() -> &'static RwLock<ConfiguredCredentials> {
    static MAP: OnceLock<RwLock<ConfiguredCredentials>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

pub fn set_configured(provider: Provider, client_id: &str, client_secret: &str) {
    // The map contains independent credential values and has no multi-field
    // transactional invariant. If an unrelated caller panics while holding
    // the lock, recovering its contents is safer than turning every future
    // account setup into another process panic.
    let mut map = configured()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = client_id.trim();
    if id.is_empty() {
        map.remove(&provider);
    } else {
        let secret = (provider == Provider::Gmail)
            .then(|| client_secret.trim())
            .filter(|secret| !secret.is_empty())
            .map(str::to_owned);
        map.insert(provider, (id.to_string(), secret));
    }
}

fn bundled_credentials(provider: Provider) -> Option<(String, Option<String>)> {
    // build.rs fills these from the mobile platform's own registrations.
    #[cfg(mobile)]
    let (client_id, client_secret) = match provider {
        Provider::Gmail => (option_env!("RMAIL_MOBILE_GOOGLE_CLIENT_ID"), None),
        Provider::Generic => return None,
    };
    #[cfg(desktop)]
    let (client_id, client_secret) = match provider {
        Provider::Gmail => (
            option_env!("RMAIL_GOOGLE_DESKTOP_CLIENT_ID"),
            option_env!("RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET"),
        ),
        Provider::Generic => return None,
    };
    // Invalid build-time defaults must not enable the sign-in buttons. Runtime
    // or user configuration may still provide a real registration.
    checked_credentials(provider, client_id?, client_secret).ok()
}

/// The custom-scheme redirect of a Google iOS OAuth client: its client ID
/// reversed into a URL scheme, as Google's own iOS libraries use.
pub fn google_reversed_client_id_redirect(client_id: &str) -> Result<String> {
    client_id
        .trim()
        .strip_suffix(".apps.googleusercontent.com")
        .filter(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        .map(|id| format!("com.googleusercontent.apps.{id}:/oauth2redirect"))
        .ok_or_else(|| {
            CoreError::Auth(
                "Google sign-in here needs an iOS OAuth client ID ending in .apps.googleusercontent.com"
                    .into(),
            )
        })
}

pub fn has_bundled_credentials(provider: Provider) -> bool {
    bundled_credentials(provider).is_some()
}

/// Resolve the OAuth registration used for a new authorization or token
/// refresh. User-entered settings win, followed by credentials compiled into
/// the application, followed by the documented rmail runtime variables.
pub fn resolve_credentials(provider: Provider) -> Result<(String, Option<String>)> {
    for_provider(provider).ok_or_else(|| CoreError::Auth("provider does not use oauth".into()))?;
    if let Some(entry) = configured()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&provider)
    {
        // An invalid saved override must not silently switch registrations.
        return checked_credentials(provider, &entry.0, entry.1.as_deref());
    }
    if let Some(entry) = bundled_credentials(provider) {
        return Ok(entry);
    }

    let (client_id_env, client_secret_env) = match provider {
        Provider::Gmail => ("RMAIL_GOOGLE_CLIENT_ID", Some("RMAIL_GOOGLE_CLIENT_SECRET")),
        Provider::Generic => {
            return Err(CoreError::Auth("provider does not use oauth".into()));
        }
    };
    if let Some(id) = std::env::var(client_id_env)
        .ok()
        .filter(|id| !id.trim().is_empty())
    {
        let secret = client_secret_env
            .and_then(|name| std::env::var(name).ok())
            .filter(|secret| !secret.trim().is_empty());
        return checked_credentials(provider, &id, secret.as_deref());
    }
    Err(CoreError::Auth(format!(
        "no app keys for {} on this device: add them under OAuth app credentials in Settings → Accounts, or build with {}",
        provider.as_str(),
        bundled_client_id_env(provider)
    )))
}

fn bundled_client_id_env(provider: Provider) -> &'static str {
    #[cfg(mobile)]
    return match provider {
        Provider::Gmail => env!("RMAIL_MOBILE_GOOGLE_CLIENT_ID_SOURCE"),
        Provider::Generic => "",
    };
    #[cfg(desktop)]
    match provider {
        Provider::Gmail => GOOGLE.client_id_env,
        Provider::Generic => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_ios_clients_redirect_to_their_reversed_client_id() {
        assert_eq!(
            google_reversed_client_id_redirect(" 1234-abc9.apps.googleusercontent.com ").unwrap(),
            "com.googleusercontent.apps.1234-abc9:/oauth2redirect"
        );
        // Anything else would not form a valid URL scheme.
        for id in [
            "",
            ".apps.googleusercontent.com",
            "1234-abc9",
            "1234 abc.apps.googleusercontent.com",
            "1234/abc.apps.googleusercontent.com",
            "1234_abc.apps.googleusercontent.com",
        ] {
            assert!(google_reversed_client_id_redirect(id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn rejects_legacy_google_placeholder_and_preserves_opaque_ids() {
        for id in [
            "",
            "test.apps.googleusercontent.com",
            " TEST.apps.googleusercontent.com ",
            "id with spaces",
        ] {
            assert!(checked_credentials(Provider::Gmail, id, None).is_err());
        }
        assert_eq!(
            checked_credentials(Provider::Gmail, " custom-google-id ", Some(" secret ")).unwrap(),
            ("custom-google-id".into(), Some("secret".into()))
        );
    }

    #[test]
    fn resolve_uses_configured_values_and_clears() {
        // Explicit settings always win, including in a release build that has
        // an official registration compiled into it.
        set_configured(Provider::Gmail, "google-id", "  s3cret ");
        let (id, secret) = resolve_credentials(Provider::Gmail).unwrap();
        assert_eq!(id, "google-id");
        assert_eq!(secret.as_deref(), Some("s3cret"));

        // Even if a valid default is bundled, an invalid explicit override
        // cannot authorize under that default's different app registration.
        set_configured(Provider::Gmail, "test.apps.googleusercontent.com", "");
        assert!(resolve_credentials(Provider::Gmail).is_err());

        // Empty id clears the custom registration. A bundled registration may
        // then become active, so only verify that the custom value is gone.
        set_configured(Provider::Gmail, "", "whatever");
        assert_ne!(
            resolve_credentials(Provider::Gmail)
                .ok()
                .map(|entry| entry.0),
            Some("google-id".to_owned())
        );
    }

    #[test]
    fn resolve_rejects_non_oauth_provider() {
        assert!(resolve_credentials(Provider::Generic).is_err());
    }
}
