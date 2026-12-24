<div align="center">
  <img src="resources/app-icon/rmail-masked.png" width="88" alt="rmail logo">
  <h1 align="center">
    rmail
  </h1>
  <p>
    <strong>English</strong> · <a href="docs/readme/README.ru.md">Русский</a>
  </p>
  <div align="center">
    <h3>A native mail, calendar and contacts client</h3>
    <p>Written in Rust with Slint. No WebView, and no browser engine behind your inbox.</p>
  </div>
  <p>
    <a href="https://github.com/denisotree/rmail/releases">Download</a> ·
    <a href="https://github.com/denisotree/rmail/issues">Report an issue</a> ·
    <a href="CONTRIBUTING.md">Contribute</a>
  </p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/denisotree/rmail?style=flat&label=license&color=2563eb" alt="License: AGPL-3.0"></a>
    <a href="https://github.com/denisotree/rmail/releases"><img src="https://img.shields.io/github/v/release/denisotree/rmail?display_name=tag&include_prereleases&sort=semver&style=flat&label=release&color=0ea5e9" alt="Latest release"></a>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/language-Rust%201.95%2B-dea584?style=flat" alt="Language: Rust 1.95+"></a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Android%20%7C%20iOS-475569?style=flat" alt="Platforms: macOS, Linux, Android, iOS">
  </p>
</div>

rmail is based on Flectar Mail. Flectar does not produce or support rmail.

rmail is a lightweight, native home for your email, calendars, and contacts.
It is built to open quickly, stay responsive, and use little memory.

## Features

| Feature | What it does |
| --- | --- |
| **Works with your accounts** | Standards-based IMAP, POP3, SMTP, JMAP, CalDAV, and CardDAV services. Gmail connects over IMAP with an app password. |
| **Offline by design** | Your mailbox and calendar are stored locally, so they stay useful without a connection. |
| **Everything in one place** | Mail, calendars, contacts, and files in one app. |
| **Private by default** | Remote images are blocked until you allow them, so tracking pixels can't report when you read a message. |
| **No WebView** | A Rust-native pipeline renders email HTML and CSS with [Blitz](https://github.com/DioxusLabs/blitz) and never runs email scripts. |
| **Made for every screen** | The same interface scales from a desktop window to a phone. |

[docs/features.md](docs/features.md) describes the features in detail:
conversation threads, tabs, profiles and account colors, signatures and
OpenPGP, storage and backups, importing accounts and mail, and more.

> [!WARNING]
> HTML email rendering is the most experimental part of rmail. Messages with
> complex or unusual markup and CSS may not render correctly yet. If one
> doesn't, please [report it](https://github.com/denisotree/rmail/issues).
> [The renderer and its CPU and GPU options](docs/features.md#html-rendering)
> are described in the features guide.

## Install

rmail is in development and not yet stable. Preview builds are on
[GitHub Releases](https://github.com/denisotree/rmail/releases).

| Platform | Download | Notes |
| --- | --- | --- |
| macOS | Application ZIP or DMG | |
| iOS (iPhone and iPad) | TestFlight | |
| Android | Signed APK | Previews and stable releases share one app identity. |
| Linux x64 and arm64 | AppImage, `.deb`, `.rpm`, Flatpak bundle, or tarball | Needs a Secret Service keyring. The Flatpak is a bundle to install by hand. |

Arch Linux users can install the [`rmail-bin`](https://aur.archlinux.org/packages/rmail-bin)
package from the AUR:

```sh
yay -S rmail-bin
# or, without a helper:
git clone https://aur.archlinux.org/rmail-bin.git && cd rmail-bin && makepkg -si
```

Signing in with Google is turned off for now. To add a Gmail account, choose
**Add mail account** and use an app password from your Google account;
[Connecting Gmail](docs/install.md#connecting-gmail) has the steps.

The [installation guide](docs/install.md) covers install commands, the Linux
keyring and desktop portal, Flatpak and RPM notes, verifying downloads, Android
signing, and iOS installation.

## Build from source

Install the [Rust toolchain](https://rustup.rs/) (1.95 or later), then run:

```bash
cargo run --bin rmail
```

[CONTRIBUTING.md](CONTRIBUTING.md) lists the checks to run before a pull
request, and [Platform architecture](platform/README.md) describes the code
layout.

## Origin

rmail started as a fork of [Flectar Mail](https://github.com/flectar/mail). It
keeps Flectar's copyright notices and the AGPL-3.0-only license; see
[LICENSING.md](LICENSING.md).

## Get involved

| Topic | Details |
| --- | --- |
| **Accessibility** | Keyboard navigation, light and dark themes, and flexible layouts, with work ongoing. [ACCESSIBILITY.md](ACCESSIBILITY.md) covers current features, testing limitations, and how to report a barrier. |
| **Security** | Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md), and keep their details out of public issues. |
| **License** | Licensed under the [GNU Affero General Public License v3](LICENSE). The [licensing overview](LICENSING.md) has the practical details. |
| **Contribute** | [CONTRIBUTING.md](CONTRIBUTING.md) explains how to help shape the project, including translations. |

## Acknowledgements

rmail is made possible by the work of these projects and their contributors:

- [Flectar Mail](https://github.com/flectar/mail), the project rmail is based on.
- [Slint](https://slint.dev/), the native UI toolkit behind the interface.
- [Blitz](https://github.com/DioxusLabs/blitz), the Rust HTML/CSS renderer from
  the Dioxus team that powers the email reading experience.
