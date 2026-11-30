# Android signing and updates

Every published APK uses `io.github.denisotree.rmail` and the certificate pinned in
`platform/android/app-signing-certificate.sha256`. This includes alpha, beta,
release-candidate, and stable versions. Android refuses to update an app that a
different key signed, so every release must keep using the same key.

The pin identifies the certificate, not its subject name: it is the SHA-256 of
the release certificate, lowercase and without colons. Never replace it, or
generate a new key, to make a failed release pass.

## How CI verifies the key

The release key and its passwords live in the `android-release` GitHub
environment, which only the default branch and `v*` tags can use; the
maintainer configures it. Before compiling, `scripts/restore-android-keystore.sh`
restores the keystore and `scripts/verify-android-keystore.sh` compares its
certificate with the pin and proves that the private key and its password are
usable. After the build, `scripts/verify-android-apk.sh` checks the finished
APK's signature against the same pin (`scripts/verify-android-signing.py`). A
missing or different key stops the release.

## Release behavior

Both workflows restore and validate the shared key before compilation, use
`scripts/build-android-release.sh`, verify the finished APK against the same
pin, and remove the runner's keystore before emulator tests. Signing passwords
are supplied only to the restore and build steps. Pull request checks use
temporary fixture keys and never receive the release environment's secrets.

The native artifact workflow publishes the signed APK for both prereleases
and stable tags. `--preview` permits missing bundled OAuth registrations only
for prerelease versions; it never changes the signing key. The production
candidate workflow requires complete OAuth registrations. Both emit an APK
and an AAB into `target/android/release/`; the native release publishes the APK.

Version codes are derived by `scripts/android-version-code.py`:

```text
major × 100,000,000 + minor × 1,000,000 + patch × 10,000 + channel
channel: alpha.N = N; beta.N = 1,000 + N; rc.N = 2,000 + N; stable = 9,999
```

For example, `0.1.0-beta.1` is `1001001` and `0.1.0` is `1009999`.
The supported ranges are major 0–20, minor and patch 0–99, and prerelease
number 1–999; values outside these ranges fail rather than collide. Every
released version must be greater than the previous release on the update path.
Rebuilding the same version produces the same code; use a new version for a
new Play upload. Do not supply unrelated workflow run numbers or reset codes
when moving to stable.

Local `scripts/build-android-test-apk.sh` builds may still use the conventional
`android` password for a developer-only key. CI redirects that entry point to
the pinned release builder, and no published workflow uses the developer key.

## Verifying an update

Before shipping, verify an actual update on an emulator or test device:
install a first signed APK, create test app data, and install the newer APK
without uninstalling (`adb install -r newer.apk`). Confirm that the data and
account settings survive and that both APK certificate fingerprints match
the committed pin. The keystore regression tests alone do not exercise the
Android package manager or application data migrations.

References: [Android app signing](https://developer.android.com/studio/publish/app-signing),
[version codes](https://developer.android.com/studio/publish/versioning), and
[GitHub Actions secrets](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-secrets).
