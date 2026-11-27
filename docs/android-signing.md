# Android signing and updates

Every published APK uses `io.github.denisotree.rmail` and the certificate pinned in
`platform/android/app-signing-certificate.sha256`. This includes alpha, beta,
release-candidate, and stable versions. Keep the original private key **and
certificate** for the lifetime of this update path: Android refuses to update an
app that a different key signed.

The pin identifies the certificate, not its subject name. Until the owner
creates rmail's own key (below), the pin file holds a value inherited from the
code rmail was forked from, no keystore matches it, and a tagged release stops
at the Android job. Do not replace it with anything but the real certificate's
digest.

## Creating the first key (the owner, once)

Requirements: Python 3.11+, a JDK with `keytool` (Java 21 recommended), and
authenticated GitHub CLI access with permission to manage repository
environments and secrets. Keep keystores outside the checkout.

1. Create a PKCS12 keystore. The store and key passwords must be equal and at
   least 16 characters; keep them in a password manager:

   ```bash
   mkdir -p ~/keys/<project>
   keytool -genkeypair -v -storetype PKCS12 \
     -keystore ~/keys/<project>/android-release.p12 -alias rmail \
     -keyalg RSA -keysize 4096 -validity 10000 \
     -dname "CN=rmail, O=denisotree"
   ```

2. Pin the certificate: its SHA-256, lowercase and without colons, goes in
   `platform/android/app-signing-certificate.sha256`.

   ```bash
   keytool -exportcert -keystore ~/keys/<project>/android-release.p12 -alias rmail \
     | shasum -a 256 | cut -d' ' -f1 > platform/android/app-signing-certificate.sha256
   ```

3. Upload the key. The script verifies the keystore against the pin and the
   private key, creates the `android-release` environment if absent, restricts
   it to the repository's default branch and `v*` tags, and sets the four
   **environment secrets**:

   ```bash
   python3 scripts/configure-android-signing.py ~/keys/<project>/android-release.p12 \
     --alias rmail --upload --repo denisotree/rmail --environment android-release
   ```

   | Secret | Value |
   | --- | --- |
   | `RMAIL_ANDROID_KEYSTORE_BASE64` | Base64 encoding of the keystore |
   | `RMAIL_ANDROID_KEYSTORE_PASSWORD` | Keystore password |
   | `RMAIL_ANDROID_KEY_ALIAS` | `rmail` |
   | `RMAIL_ANDROID_KEY_PASSWORD` | Private-key password; the same as the store password for PKCS12 |

4. Commit the pin. Add the certificate's SHA-1
   (`keytool -list -v -keystore ~/keys/<project>/android-release.p12 -alias rmail`)
   to the Android OAuth client in Google Cloud, as
   [Setting up Google sign-in](google-oauth-setup.md) describes.

An existing environment's protection rules are preserved. An environment with
no branch restrictions is rejected. An empty edit field on GitHub does not show
whether a stored secret has a value: saved secret values are not returned for
inspection. Base64 is encoding, not encryption.

To change a password later without changing the key, pass `--output` to
`configure-android-signing.py`; it re-encrypts the same private key and
certificate into a new file and refuses to overwrite one. To update the secrets
manually after configuring the environment:

```bash
set -o pipefail
base64 < "$HOME/keys/<project>/android-release.p12" |
  gh secret set RMAIL_ANDROID_KEYSTORE_BASE64 --repo denisotree/rmail --env android-release
gh secret set RMAIL_ANDROID_KEYSTORE_PASSWORD --repo denisotree/rmail --env android-release
gh secret set RMAIL_ANDROID_KEY_ALIAS --repo denisotree/rmail --env android-release
gh secret set RMAIL_ANDROID_KEY_PASSWORD --repo denisotree/rmail --env android-release
```

The final three commands prompt for the corresponding value. Do not pass
passwords on the command line or paste them into issues, chat, or logs.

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

## Backups, recovery, and Google Play

Store the keystore in a secure backup outside this machine and GitHub, and
store its password in your password manager. Test the backup with the
verification/setup command. GitHub
secrets are not a downloadable backup. If a secret is deleted, restore the
same keystore and credentials. Never regenerate the key or change the pin to
make a failed release pass.

When enrolling in Play App Signing, supply this existing **app signing key**
so that Play and GitHub APKs have the same signing identity. Having Google
generate a different app key would break this update path. Configure a
separate **upload key** for later AAB submissions; that key authorizes uploads
and must not replace the key signing GitHub APKs. The current AAB is signed
with the app key for initial enrollment; separate upload-key automation must
be configured when Play is introduced.

Before shipping, verify an actual update on an emulator or test device:
install a first signed APK, create test app data, and install the newer APK
without uninstalling (`adb install -r newer.apk`). Confirm that the data and
account settings survive and that both APK certificate fingerprints match
the committed pin. The keystore regression tests alone do not exercise the
Android package manager or application data migrations.

References: [Android app signing](https://developer.android.com/studio/publish/app-signing),
[version codes](https://developer.android.com/studio/publish/versioning), and
[GitHub Actions secrets](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-secrets).
