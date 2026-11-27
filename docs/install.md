# Installing rmail

rmail is in development and isn't stable yet. Preview builds are
published on [GitHub Releases](https://github.com/denisotree/rmail/releases). The
[README](../README.md#install) lists the files for each platform.

The builds from GitHub Releases tell you when a newer version is out. Once a
day, rmail asks GitHub for the list of releases, without any account or
mail details, and a newer one shows up in the sidebar and in Settings → About,
where you can also turn the check off. Copies that update another way, such as
a distribution's package, don't ask. The AUR's `rmail-bin` repackages the
GitHub tarball, so it asks too; if your AUR helper keeps it current, turn the
check off in Settings → About.

## Signing in to Gmail

Gmail sign-in needs a Google OAuth registration. Official builds carry rmail's
own, so they offer **Sign in with Google**. Google has not verified rmail, so
it first shows "Google hasn't verified this app": choose **Advanced**, then
**Go to rmail**. Until Google verifies it, the registration is capped at 100
users; if it is full, use your own keys in **Sign-in settings**, an app
password, or an IMAP, POP3, or JMAP account.

Builds without OAuth app keys keep **Sign in with Google** off. Connect Gmail
with an app password through **Connect another provider**, or use the
**Sign-in settings** cog on the welcome screen to save your own Google app
registration. Custom keys are shared with Settings and take precedence over
bundled keys; clearing a custom client ID restores the defaults when
available. A Google app needs the Gmail API turned on in its Google Cloud
project, and the Google Drive API as well for sending large files from Google
Drive. [Setting up Google sign-in](google-oauth-setup.md) walks through
creating the project and building with your keys.

## macOS

Tagged releases are signed with a Developer ID certificate and notarized by
Apple, so Gatekeeper opens them without extra steps. Builds you make locally or
start by hand from a branch are ad-hoc signed and not notarized, so macOS shows
a security prompt for them. Install updates manually. On macOS, move rmail to
the Applications folder and open it from there: macOS may not show
notifications from a copy anywhere else, such as one in a temporary folder.

On macOS, the PDF preview runs in a sandbox that can't read the installed
fonts. PDFs that don't embed their fonts are drawn with built-in fonts
instead, and Chinese, Japanese or Korean text in such fonts doesn't show in
the preview.

## Linux

### Installing a package

Each Linux download has an x64 build and an arm64 build for 64-bit Arm
computers. Run `uname -m` to see which one you need (`x86_64` or `aarch64`).
The commands below install the x64 files, and the arm64 files install the same
way. The file names carry the release's version; the `.deb` file name writes a
prerelease's `-` as `.`.

The Debian and RPM packages are called `rmail-client`, because Debian, Ubuntu
and openSUSE already have a package called `rmail` (sendmail's UUCP mail
handler). The command they install is still `rmail`. On Fedora and openSUSE the
RPM can't be installed next to sendmail's `rmail`, which uses the same
`/usr/bin/rmail`.
On Debian and Ubuntu the deb declares a conflict with `rmail` too, because
Ubuntu looks in `/usr/sbin` before `/usr/bin` and would start sendmail's
`/usr/sbin/rmail` instead of the client.

```bash
sudo dnf install ./rmail-client-<version>-linux-x64.rpm
sudo zypper --no-gpg-checks install ./rmail-client-<version>-linux-x64.rpm
sudo apt install ./rmail-client_<version>_amd64.deb
flatpak install --user ./rmail-<version>-linux-x64.flatpak
flatpak run io.github.denisotree.rmail
chmod +x rmail-<version>-linux-x64.AppImage && ./rmail-<version>-linux-x64.AppImage
```

The tarball (`rmail-<version>-linux-x64.tar.gz`) unpacks to an `rmail/` folder
that runs from wherever you put it: start `rmail/bin/rmail`. The PDF library
is in `rmail/lib/rmail/`, and the desktop entry, icons and licenses are in
`rmail/share/`, so a distribution package can copy the folder into `/usr`.

On Arch Linux, install the [`rmail-bin`](https://aur.archlinux.org/packages/rmail-bin)
package from the AUR, which unpacks that tarball.

### Raspberry Pi

Use the arm64 packages with the 64-bit Raspberry Pi OS. Every release checks
that they load with the 16 KiB memory pages of the Raspberry Pi 5 kernel.
Raspberry Pi OS kernels don't include Landlock, which lets the sandboxed PDF
preview read the system fonts and nothing else. There the preview can't open
any file, so PDFs that don't embed their fonts are drawn with built-in fonts
instead.

### RPM

The RPMs support Fedora 43 and 44, openSUSE Tumbleweed and Leap 16.0, and Red
Hat Enterprise Linux 10 and its rebuilds, on x86_64 and aarch64. Use `dnf` on
Fedora and Enterprise Linux, and `zypper` on openSUSE. They are not signed:
`SHA256SUMS` and the attestations in [Verifying a download](#verifying-a-download)
cover them, and a new release is a new download, because there is no
repository to update from. Release builds use Fedora 43 as their compatibility
baseline; each RPM must pass installation, PDF rendering, startup, and removal
checks in clean containers of every one of them before publication, with
AlmaLinux 10 standing in for Enterprise Linux. Startup is checked on X11 and
Wayland, and on Wayland only for Enterprise Linux 10, which no longer ships an
X server. Enterprise Linux 9 is not supported, because its C library is older
than the one the app needs; use the Flatpak there. If Discover reports a
generic conflict, run the install command above and include its dependency
error in your bug report.

The RPM carries no signature, so `zypper` stops at it unless told to go on, and
that is what `--no-gpg-checks` does; `dnf` does not check the signature of a
local file by default, so its command needs no flag. `SHA256SUMS` and the
attestations vouch for the file instead. Check the download against
`SHA256SUMS` first, as [Verifying a download](#verifying-a-download) describes.

### Flatpak

The Flatpak is provided as a standalone bundle: it has no repository to update
from, so install a newer bundle to update. It has
no tray icon, because the tray backend can't use a sandbox-safe D-Bus name yet.
Instead, **Keep running in the background** in Settings → General keeps it
checking for new mail after you close the window, once the desktop's Background
portal allows it. Open rmail again to bring the window back, and press
Ctrl+Q in it to quit. GNOME also lists it under Background Apps in the system
menu, where you can quit it too.
Starting automatically at sign-in goes through the same portal, and starts
without a window while background mode is on.

### Keyring

On Linux, passwords, OAuth tokens, and API keys are kept in the system keyring
through the freedesktop Secret Service, never in rmail's database. Any
Secret Service provider works, on any desktop or window manager, sway included:
GNOME Keyring, KWallet, or KeePassXC with its Secret Service integration turned
on. If the session has no default keyring yet, adding the first account asks
the provider to create one, and the provider asks you to choose its password.
Without a provider, adding an account stops with an error that says what is
missing, because rmail never stores secrets anywhere less safe.

The Flatpak doesn't reach into your keyring. It asks the desktop's Secret
portal for a key that the keyring keeps for rmail alone, and keeps its
secrets in a file sealed with that key, in
`~/.var/app/io.github.denisotree.rmail/data`. GNOME Keyring and KWallet (KDE Frameworks
6.2 and later) provide the portal. Desktops without it, such as sway, keep
using the keyring directly once you allow it:

```bash
flatpak override --user --talk-name=org.freedesktop.secrets io.github.denisotree.rmail
```

The Flatpak bundle from GitHub can still reach the keyring, so accounts whose
secrets are stored in the keyring move into the sealed file the first time
they are used, and leave the keyring.

### Desktop portal

Linux desktop OAuth also opens the system browser through the desktop portal,
so the session needs an `xdg-desktop-portal` backend as well as the keyring
described above. Release builds stop before opening the OAuth page when secure
credential storage is unavailable, so an authorization grant can never be
completed without a safe place to persist it.

## Verifying a download

Each GitHub release includes `SHA256SUMS` and signed build-provenance
attestations. With GitHub CLI installed, verify a download with
`gh attestation verify <download> --repo denisotree/rmail`.

## Android

Android alpha, beta, release-candidate, and stable builds use one package
(`io.github.denisotree.rmail`) and one persistent signing identity. Later
versions can update the app in place and retain local data.

Both Android release workflows use the `android-release` GitHub environment.
They require the same keystore and password secrets, verify the public
certificate against `platform/android/app-signing-certificate.sha256`, and
derive Android version codes from the release version. A missing or different
key blocks publication. **Do not generate a replacement key or change the
pinned fingerprint for a routine release.** Password changes preserve the
identity when the original private key and certificate are retained.

See [Android signing setup and recovery](android-signing.md) for creating the
first key, the required secrets, backups, and Play App Signing.

Local developer builds can still generate a local test key. They only update
installations signed with that same local key.

## iOS

The iOS app runs on iPhone and iPad with iOS 17 or later. It is distributed
through [TestFlight](https://testflight.apple.com), Apple's beta-testing app,
and rmail isn't on the App Store yet. There is no public TestFlight link and
no download on the release page: ask the owner for an invite.

1. Open an [issue](https://github.com/denisotree/rmail/issues) asking for a
   TestFlight invite. The owner will tell you where to send the email address
   of your Apple Account.
2. Install **TestFlight** from the App Store.
3. Open the invitation email on your device, tap **View in TestFlight** (or
   enter the redeem code the owner sends), and tap **Install**.

TestFlight builds stop opening after 90 days; install the newest build from
TestFlight, which also offers every new release as an update.

rmail checks for new mail in the background when iOS lets it, and shows
notifications for it, as
[New-mail notifications](features.md#new-mail-notifications) describes.

Releases built with a bundled iOS registration sign in to Gmail directly. Your
own keys in **Sign-in settings** must be an iOS registration: a Google OAuth
client of type iOS.

## Building from source

Install the [Rust toolchain](https://rustup.rs/), then run:

```bash
cargo run --bin rmail
```

On Linux, the app needs the keyring and desktop portal described above. The
iOS app builds with Xcode, as [platform/ios](../platform/ios/README.md)
describes.

Podman and Docker development shells commonly have neither the host session
D-Bus nor the host browser's loopback network. Debug builds support that setup
with a clearly marked, owner-only development credential file and an accordion
for pasting the final loopback callback URL. The file backend is excluded from
release builds.
