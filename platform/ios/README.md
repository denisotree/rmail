# iOS platform

`platform/ios` hosts the iOS app: the [XcodeGen](https://github.com/yonaskolb/XcodeGen)
project, the Objective-C bridges that `build.rs` compiles into the Rust
binary, and the Xcode build phase that runs Cargo. `src/platform/ios.rs` is
the application side of the host contract in
[platform/README.md](../README.md).

Releases ship through TestFlight, not as a download;
[docs/install.md](../../docs/install.md#ios) explains how to get an invite.

## Building

On a Mac with Xcode:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
brew install xcodegen
cd platform/ios
xcodegen generate
open Rmail.xcodeproj
```

Choose a simulator, or your team under **Signing & Capabilities** to run on a
device. The **Build Rust application** phase builds `rmail` with Cargo
for each architecture Xcode asks for and embeds PDFium as a framework.

`scripts/package-ios.sh target/ios` builds what pull requests check: an
unsigned archive, stamped with the `Cargo.toml` version, which nothing
publishes. `project.yml` holds default versions for builds started from Xcode;
the script overrides `MARKETING_VERSION` and `CURRENT_PROJECT_VERSION` on the
command line.
`CFBundleShortVersionString` takes only numbers, so prereleases share it, and
`CFBundleVersion` follows the Android version sequence (`0.1.0-beta.1` is build
`1001001`), which keeps every TestFlight build newer than the last.

## TestFlight

`scripts/package-ios.sh target/ios --testflight` signs the archive
automatically and uploads it to App Store Connect, where it appears in
TestFlight after processing. It needs an App Store Connect API key allowed to
manage certificates and profiles, so Xcode can create them, and the team:

```sh
export RMAIL_APPLE_TEAM_ID=<team id>
export RMAIL_ASC_KEY_PATH=<path to AuthKey_<key id>.p8>
export RMAIL_ASC_KEY_ID=<key id>
export RMAIL_ASC_ISSUER=<issuer id>
```

`ExportOptions.plist` asks for `app-store-connect` with `destination` `export`;
the script adds `teamID` to a copy, so no team is committed, signs
`<output>/export/Rmail.ipa` with the API key, and uploads it with
`xcrun altool --upload-app` and the same key. xcodebuild's own upload
(`destination` `upload`) fails on Xcode 26 with "Account credentials have
expired" even though the key signs. `Info.plist` sets
`ITSAppUsesNonExemptEncryption` to `false`, because rmail uses only standard
TLS, so App Store Connect asks no export-compliance question. The app must
exist in App Store Connect first; the maintainer sets it up and configures the
signing secrets of the `apple-release` environment.

## Accounts and sign-in

Account secrets live in the Keychain, readable once the device has been
unlocked after starting up and never restored onto another device
(`src/platform/keychain.rs`).

Google sign-in is off for new accounts (`GOOGLE_SIGN_IN` in
`crates/rmail-core/src/oauth/providers.rs`). When it's used, Gmail signs in
through `ASWebAuthenticationSession`, which shows
Google's page in a system sheet and hands its redirect back to the app
(`src/platform/web_authentication.rs`). Google needs:

- **Google** gives every platform its own OAuth client. In the Google Cloud
  project of the desktop client, create an OAuth client of type **iOS** for
  the bundle ID `io.github.denisotree.rmail` and store its ID as the
  `RMAIL_GOOGLE_IOS_CLIENT_ID` repository secret. The client has no secret
  and redirects to its reversed client ID,
  `com.googleusercontent.apps.<id>:/oauth2redirect`.
Local builds read `RMAIL_GOOGLE_IOS_CLIENT_ID` from the environment.
Without it, people can enter their own iOS registration in **Sign-in
settings**.

## Releases

Tag pushes run the iOS job in `native-platforms.yml`, which uploads the build
to TestFlight with the secrets of the `apple-release` environment, the one the
macOS job uses. Other runs build the unsigned archive and publish nothing. The
GitHub release has no iOS download and does not wait for this job.

## Known limitations

- Mail syncs while the app is open. There is no background refresh or
  notification support yet.
- TestFlight builds expire after 90 days, and external testers need Apple's
  beta review for the first build of a version.
- Mobile document transfers are capped at 512 MiB, as
  [platform/README.md](../README.md#known-gaps) describes.
