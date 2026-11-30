# rmail privacy policy

rmail is an email, calendar and contacts client that runs on your device. It
has no server of its own and no account system, and it collects no analytics
or telemetry.

## Your mail, calendar and contacts

rmail connects directly from your device to the providers you add (for
example Google, or any IMAP, POP3, SMTP, JMAP, CalDAV or CardDAV server). Your
messages, events, contacts and settings are stored on your device. Passwords
and sign-in tokens are kept in the system's credential store (Keychain on
macOS and iOS, the Secret Service on Linux, the Android Keystore).

Nothing is sent to the rmail developers.

## Google user data

When you sign in with Google, rmail asks only for the access it needs to work
as your mail client:

- `https://mail.google.com/` — read, send and organise your Gmail over IMAP and
  SMTP;
- `https://www.googleapis.com/auth/calendar` — show and edit your Google
  Calendar;
- `https://www.googleapis.com/auth/drive.file` — store large attachments you
  choose to share as Drive links; rmail sees only files it created;
- `https://www.googleapis.com/auth/gmail.settings.basic` — turn your Gmail
  automatic replies (vacation responder) on and off when you set them in rmail;
- `openid`, `email`, `profile` — identify the account you signed in to.

This data is used only to show your own mail, calendar and files to you on
your device and to carry out the actions you ask for. It is not sent to the
rmail developers or anyone else, not used for advertising, not sold, and not
used to train AI or machine-learning models.

rmail's use and transfer of information received from Google APIs adheres to
the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy),
including the Limited Use requirements.

You can revoke rmail's access at any time at
<https://myaccount.google.com/permissions>, and removing the account in rmail
deletes its local data from your device.

## Other connections rmail makes

- **Account setup.** To find the server settings for a new address, rmail
  looks up the address's domain (not the full address) in Mozilla's public
  [Thunderbird ISPDB](https://autoconfig.thunderbird.net) and at the
  provider's own autoconfiguration addresses.
- **Sender icons.** To show a sender's logo, rmail requests the icon for the
  sender's domain (not the address) from <https://twenty-icons.com>.
- **Update checks.** Builds that check for updates ask GitHub
  (`api.github.com`) for the list of rmail releases. Distribution packages
  that update through the system package manager don't.
- **Remote images.** Images that messages load from the internet are blocked
  until you allow them.

These services receive the request and your IP address, as any website would,
under their own privacy policies.

## Contact

Questions about this policy: open an issue at
<https://github.com/denisotree/rmail/issues>.
