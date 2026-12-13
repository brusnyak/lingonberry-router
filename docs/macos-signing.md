# macOS signing and privacy prompts (TCC)

macOS stores privacy grants (Files and Folders, Photos, Automation, ...) against the app's code identity.
An ad-hoc signature (`codesign -s -`) has no stable identity: the designated requirement is the cdhash, which
changes on every build, so every reinstall forgets all grants and macOS asks again.

`scripts/build_mac_app.sh` signs with the first available of:
1. `LINGONBERRY_SIGN_IDENTITY` (or `CODESIGN_IDENTITY`) env var
2. a `Developer ID Application` identity
3. a self-signed `Lingonberry Local Signing` identity
else ad-hoc, with a printed warning. The bundle id stays `dev.lingonberry.router`.

## One-time owner steps: self-signed certificate
1. Open Keychain Access > menu Keychain Access > Certificate Assistant > Create a Certificate...
2. Name: `Lingonberry Local Signing`. Identity Type: Self Signed Root. Certificate Type: Code Signing.
3. Create. Make sure it is in the `login` keychain.
4. Verify: `security find-identity -v -p codesigning` lists `"Lingonberry Local Signing"`.
   If it shows as not trusted, double-click the cert > Trust > Code Signing: Always Trust.
5. Rebuild and reinstall: `scripts/build_mac_app.sh --install`. Grant each prompt once; it now persists.

## Why prompts still happen
The app spawns `lingonberry-core serve`, so any worker process the daemon starts (`find`, `osascript`, shell
commands run by agents) is attributed to the app as the "responsible process". Their access to Desktop,
Documents, other apps' data, Photos etc. prompts under the app's name. Lingonberry's own discovery never reads
those locations by default (`TCC_PROTECTED_DIRS` test in `core/src/discovery.rs`); extra project roots are
opt-in via `~/.lingonberry/project-roots.json`.
