# Releasing without GitHub's Macs

A release normally needs nothing from here: pushing the tag makes
`native-platforms.yml` build and publish everything. GitHub sometimes has no
macOS machine to give ("The job was not acquired by Runner"), for hours at a
time. Then GitHub builds the other platforms, and the maintainer's Mac builds
macOS. Try `gh run rerun <run-id> --failed` first.

It takes an Apple silicon Mac with Xcode, Rosetta, rustup and `gh`, the
`RMAIL_MACOS_SIGN_IDENTITY` and `RMAIL_ASC_*` variables, and the desktop app
keys in `.env` (`docs/google-oauth-setup.md`).

1. Run what the missing `Lint macOS` job runs, on the commit to release. If
   `Lint iOS` is missing too, take its command from `quality.yml`:

   ```sh
   cargo clippy --workspace --all-targets --locked -- -D warnings
   ```

2. Push the tag, and wait until the run it started has ended. Every job that
   doesn't need a Mac has to pass.
3. Build, sign and notarize macOS from the tag, and put the files in a draft
   release. Apple silicon and Intel are built apart, one after the other or at
   once where the Mac has the memory. Without `--upload` nothing is sent:

   ```sh
   scripts/release-macos.sh arm64 vX.Y.Z --upload
   scripts/release-macos.sh x64 vX.Y.Z --upload
   ```

   A build that stopped goes on where it was when it's started again.

4. Publish. This checks the tag's run, attests what GitHub built, writes
   `SHA256SUMS` over all the files and publishes the release:

   ```sh
   gh workflow run finish-release.yml -f tag=vX.Y.Z -f run_id=<run-id>
   ```

5. Never rerun the tag's `Publish GitHub Release` job afterwards. TestFlight has
   its own job, so rerun `iOS app (TestFlight)` once there are machines, or
   upload with `scripts/package-ios.sh target/ios --testflight`.

The macOS files of such a release have no GitHub attestation, since GitHub
didn't build them. Apple's notarization and `SHA256SUMS` cover them.
