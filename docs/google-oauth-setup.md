# Setting up Google sign-in

rmail signs in to Gmail with OAuth. A build can only offer **Sign in with
Google** when it carries a Google OAuth client ID. This guide creates one
Google Cloud project with the clients rmail needs and wires them into a build.
Builds without a client ID keep the button off and point to app passwords and
to your own keys in **Sign-in settings**.

Keep real IDs out of the repository: they go in `.env` (ignored by git) and in
CI secrets.

## 1. Create the project and turn on the APIs

1. Open the [Google Cloud console](https://console.cloud.google.com), choose
   **New project** and name it `rmail`.
2. Under **APIs & Services > Library**, enable:
   - **Gmail API**
   - **Google Calendar API** and **CalDAV API**, for calendar sync
   - **Google Drive API**, for sending large files by link

## 2. Configure the consent screen

1. Under **Google Auth Platform > Branding**, set the app name (`rmail`), a
   support email and a developer contact email. Skip the logo: with one,
   Google asks for brand verification.
2. Under **Audience**, choose user type **External**, then **Publish app** so
   the status reads **In production**. Do not start Google's verification.
   Without it the app works for up to **100 users**, and Google warns each
   user once that it has not verified rmail.
3. Under **Data access > Add or remove scopes**, add exactly the scopes the
   code requests (`crates/rmail-core/src/oauth/providers.rs`).

   Requested at every Google sign-in:

   | Scope | Why |
   | --- | --- |
   | `https://mail.google.com/` | IMAP and SMTP over XOAUTH2, including permanent delete |
   | `openid`, `email`, `profile` | The account's address, name and picture |

   Requested later, only when the user turns the feature on:

   | Scope | Why |
   | --- | --- |
   | `https://www.googleapis.com/auth/calendar` | Calendar sync over CalDAV |
   | `https://www.googleapis.com/auth/drive.file` | Sending large files by link; reaches only files rmail made |
   | `https://www.googleapis.com/auth/gmail.settings.basic` | Automatic replies (the vacation responder) |

## 3. Create the OAuth clients

Under **Clients > Create client**, make one client per platform:

| Platform | Client type | Settings | Build variable |
| --- | --- | --- | --- |
| macOS, Linux | **Desktop app** | name `rmail desktop` | `RMAIL_GOOGLE_DESKTOP_CLIENT_ID` and `RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET` |
| Android | **Android** | package `io.github.denisotree.rmail`, SHA-1 of the signing certificate | `RMAIL_GOOGLE_ANDROID_CLIENT_ID` |
| iOS | **iOS** | bundle ID `io.github.denisotree.rmail` | `RMAIL_GOOGLE_IOS_CLIENT_ID` |

The Android SHA-1 is the one of the key that signs the release APK. Print it
from a signed APK with `scripts/android-signing-identities.sh <apk>`, which
prints the package name and the `Google Android OAuth SHA-1`. See
[Android signing setup and recovery](android-signing.md) for the key itself.

Android and iOS clients have no secret.

## 4. Give the keys to the build

**Local builds.** Copy `.env.example` to `.env` in the repository root (it is
ignored by git) and fill in the desktop pair:

```sh
RMAIL_GOOGLE_DESKTOP_CLIENT_ID=<id>.apps.googleusercontent.com
RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET=<secret>
```

A variable of the same name in the environment wins over `.env`. The mobile
IDs are read only from the environment, as `RMAIL_GOOGLE_ANDROID_CLIENT_ID`
and `RMAIL_GOOGLE_IOS_CLIENT_ID`. Then run `cargo run --bin rmail`; the build
reruns when `.env` or those variables change.

**Releases.** Store the same names as GitHub secrets
(`gh secret set RMAIL_GOOGLE_DESKTOP_CLIENT_ID -R <owner>/rmail`, and so on).
The Android secret belongs to the `android-release` environment.

## 5. What users see, and abuse

On first sign-in Google shows "Google hasn't verified this app". The user
chooses **Advanced**, then **Go to rmail**. The welcome screen says so under
the button.

The client ID and the desktop "secret" are not secret: they are compiled into
every copy of rmail and can be read out of it, as in every open-source mail
client. PKCE, the loopback redirect and the user's own consent protect the
sign-in. If someone misuses your client ID, for example by using up the
100-user limit, create a new Desktop client, replace the secrets, publish a
release and delete the old client.

To use your own keys without a custom build, enter them under **Sign-in
settings** in the app. They take precedence over bundled keys.
