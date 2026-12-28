# Releases

## Channels

| Branch | Channel | Version | GitHub release |
| --- | --- | --- | --- |
| `main` | stable | `X.Y.Z` | `vX.Y.Z`, marked Latest |
| `testing` | beta | `X.Y.Z-testing.N` | `vX.Y.Z-testing.N`, a prerelease. Its installer and manifest are also copied to the permanent `channel-testing` prerelease. |

A push or a merged pull request on either branch publishes (`.github/workflows/release.yml`). Changes that only touch Markdown, `docs/`, `LICENSE` or `.gitignore` do not. No other branch publishes. Pull requests run `ci.yml`, which builds and tests without publishing.

Each install follows only its own channel, which it knows from its own version.

## Version numbers

Versions come from the `v*` tags. Nothing is committed back, so never delete or move one of those tags.

- The first push to `main` publishes `1.0.0`. Betas before it are `1.0.0-testing.1`, `.2`, and so on.
- Each stable release adds one to the patch number. Patch and minor run from 0 to 99, then carry: `1.0.99` is followed by `1.1.0`, `1.99.99` by `2.0.0`.
- A beta is the next stable plus a counter: after `v1.0.3`, betas are `1.0.4-testing.1`, `.2`, and so on. The counter restarts after each stable release.
- A beta never drops below a beta not yet released as stable, so a minor or major bump on `testing` holds until stable passes it.
- To jump ahead, run the workflow by hand with a `minor` or `major` bump, or set a higher version in the root `package.json`.

`bun run version:next` prints what the next stable release would be. Add `--branch testing` to see the next beta.

## Publishing by hand

Actions, Release, Run workflow. Pick the branch (`main` or `testing`) and the bump. Uncheck **publish** for a test run: everything is built and checked, and the files are kept as a workflow artifact for 3 days.

## What a run does

1. **Version and checks** (Linux): resolve the version, stamp it into every `package.json`, `tauri.conf.json` and the Cargo manifests, build the UI, extension and unsigned APK, run Java protocol tests, the network guard, type checks, `bun test` and the core tests.
2. **Windows checks** and **Windows build**, side by side. Checks: Clippy and the remaining Rust tests. Build: the host, the UI and the extension (`scripts/prepare.mjs`), the NSIS installer, the installer hook tests against the real `makensis`, and the extension packed as `obskure-extension.zip`.
3. **Publish**: sign the APK, check its signing certificate, write release notes, write and sign `release.json`, upload everything to a draft release, check every file name and size, then publish. For a beta, update `channel-testing`: installers first, then `release.json` and its signature, then remove older installers.

The signing key is only available to the publish step, which runs on a fresh runner and does not compile anything.

## Files on a release

| File | Release |
| --- | --- |
| `Obskure_X.Y.Z_x64-setup.exe` | Its version. Betas also on `channel-testing`. |
| `obskure.apk` | Stable release. |
| `obskure-testing.apk` | Beta release and `channel-testing`. |
| `obskure-extension.zip` | Its version. The same files the installer puts in `extension\`. |
| `release.json`, `release.json.sig` | Its version. Betas also on `channel-testing`. |
| `obskure-testing-setup.exe` | `channel-testing` only: the newest beta under a fixed name, for download links. |

## Android

Build with JDK 17, Android platform 35, Build Tools 36.0.0 and curl. The build downloads ZXing Core 3.5.3 from Maven Central and verifies its pinned SHA-256 before compilation, including cached copies in `target/android/deps`. Run `bun scripts/android.mjs 1.0.1-testing.4` for an unsigned APK in `target/android`. The build uses the same version resolver as Windows. Stable uses package `dev.obskure.phone` and testing adds `.testing`. The code is (major * 10000 + minor * 100 + patch) * 1000 + beta iteration (0 on stable). Iterations above 999 fail the build.

Android compares its version with the linked Windows build or its verified update offer, only within the same channel. Updates opens the fixed channel APK in the system browser, also available without a PC. Android enforces package signing continuity and blocks normal downgrades. The APK digest is included in the signed manifest for independent verification. Android does not itself verify minisign. Verify the first install with `apksigner verify --print-certs` and the certificate digest in IDS.md.

## How an install finds updates

Stable installs read `release.json` from the latest release, which GitHub never sets to a prerelease. Beta installs read it from `channel-testing`, which only beta runs write.

With the GitHub CLI:

```sh
gh release download --repo MusicMaster4/obskure --pattern "release.json*"                  # stable
gh release download channel-testing --repo MusicMaster4/obskure --pattern "release.json*"  # beta
gh release download <tag> --repo MusicMaster4/obskure --pattern <installer.name>           # the installer
```

With `curl.exe`, which only works while the repository is public:

```
https://github.com/MusicMaster4/obskure/releases/latest/download/release.json
https://github.com/MusicMaster4/obskure/releases/download/channel-testing/release.json
https://github.com/MusicMaster4/obskure/releases/download/<tag>/<installer.name>
```

`release.json`:

```json
{
  "version": "1.0.4",
  "channel": "stable",
  "tag": "v1.0.4",
  "notes": "- Faster unlock",
  "pub_date": "2027-01-05T12:00:00Z",
  "installer": { "name": "Obskure_1.0.4_x64-setup.exe", "size": 6123456, "sha256": "<64 hex characters>" }
}
```

`release.json.sig` is a plain minisign signature, the four lines `minisign_verify::Signature::decode` reads. Its trusted comment ends with `version:X.Y.Z`. The app then:

1. Verifies the signature with the public key in `docs/IDS.md`, compiled into the app.
2. Requires the same channel and a strictly newer version, so an old signed release cannot be replayed.
3. Downloads `installer.name` from the release `tag`, checks its size and SHA-256 with the file held open, and runs it with `/P /R`: passive, then the app restarts.

To see what an install at some version would be offered, with the download verified and never started:

```sh
cargo run -p obskure --example live-update -- 1.0.0-testing.1
```

To roll back, publish a fix. Installs never move to an older version.

## Setup, once

1. **Signing key.** The public half is in `docs/IDS.md`. A new key pair (`bun tauri signer generate -w <file>`) means updating that table and the app, and installs that still carry the old key will refuse releases signed with the new one.
2. **Environment.** Settings, Environments, New environment `release`. Under deployment branches, allow only `main` and `testing`. Add two secrets there:
   - `TAURI_SIGNING_PRIVATE_KEY`: the contents of the private key file, not its path.
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password.
   - `ANDROID_KEYSTORE` holds the base64 PKCS12 file with alias `obskure`. Keep a private backup.
   - `ANDROID_STORE_PASSWORD` opens the store and key. Both channels use the same certificate.

   Repository secrets with the same names also work, but then any branch's workflow can reach them. If the environment does not exist, GitHub creates it on the first run without the branch rule.
3. **Permissions.** Each job asks for what it needs (`contents: write` only for publishing), so the default read-only workflow token is enough.
4. Documentation-only pushes skip the release.

## Checks you can run locally

| What | Command |
| --- | --- |
| Next version | `bun run version:next` |
| All script tests, including a signing round trip with a throwaway key | `bun test scripts` |
| Installer hooks against the real `makensis` (Windows) | `OBSKURE_NSIS_TEST=1 bun test scripts/hooks.test.mjs` |
| Network guard on the built files | `bun scripts/guard.mjs --require-dist` |
