//! Well-known server settings for OAuth providers. Password/IMAP presets for
//! Fastmail, iCloud, and similar providers live in the Slint onboarding flow.

use crate::models::{ConnectionSecurity, MailConnectionSettings, MailProtocol};

pub struct ProviderServers {
    pub mail_protocol: MailProtocol,
    pub incoming_host: &'static str,
    pub incoming_port: u16,
    pub incoming_security: ConnectionSecurity,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub smtp_security: ConnectionSecurity,
}

/// Whether `host` belongs to Microsoft's mail service (Office 365 and
/// Outlook.com), which throttles concurrent IMAP streams and saves a Sent copy
/// of every message submitted over SMTP.
pub fn microsoft_hosted(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    ["office365.com", "outlook.com"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// Whether `host` is Gmail's SMTP server, which saves a Sent copy of every
/// message submitted to it.
pub fn gmail_smtp(host: &str) -> bool {
    let host = host.trim();
    ["smtp.gmail.com", "smtp.googlemail.com"]
        .iter()
        .any(|gmail| host.eq_ignore_ascii_case(gmail))
}

impl ProviderServers {
    pub fn connection(&self) -> MailConnectionSettings {
        MailConnectionSettings::new(self.incoming_security, self.smtp_security)
    }
}

/// Gmail synchronizes and sends through its REST API. The IMAP and SMTP
/// endpoints are recorded for completeness and are not contacted.
pub const GMAIL: ProviderServers = ProviderServers {
    mail_protocol: MailProtocol::Gmail,
    incoming_host: "imap.gmail.com",
    incoming_port: 993,
    incoming_security: ConnectionSecurity::Tls,
    smtp_host: "smtp.gmail.com",
    smtp_port: 465,
    smtp_security: ConnectionSecurity::Tls,
};
