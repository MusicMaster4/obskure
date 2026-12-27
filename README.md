<p align="center"><img src="docs/images/banner.png" alt="Obskure" width="100%"></p>

A password manager for Windows that never goes online. The vault stays on your disk, opens with your master password, this computer's TPM and an authenticator code, and a small Chrome extension asks the app for one login at a time.

<p align="center"><img src="docs/images/app-vault.png" alt="The vault" width="100%"></p>

## Download

| Channel | Who it is for | Installer |
| --- | --- | --- |
| Stable | Everyone | [Latest release](https://github.com/MusicMaster4/obskure/releases/latest) |
| Beta | Trying new builds early | [obskure-testing-setup.exe](https://github.com/MusicMaster4/obskure/releases/download/channel-testing/obskure-testing-setup.exe) |

Windows 10 or 11, 64-bit. The repository is private, so sign in to GitHub with an account that can see it. Each install updates only from its own channel, and the extension updates with the app.

## Install

1. Run the installer. Windows asks once, and Obskure goes to `C:\Program Files\Obskure`.
2. Open Obskure and create the vault: master password, authenticator, recovery key.
3. Connect Chrome: in `chrome://extensions` turn on Developer mode, choose **Load unpacked** and pick `C:\Program Files\Obskure\extension`. Compare the code the extension shows and click **Allow** in the app.

The app walks you through step 3 with buttons that do it. In Edge, Brave, Chromium or Vivaldi, load the same folder. Each release also carries the extension as `obskure-extension.zip`.

## Security

```
extension ── native messaging ── obskure-host.exe ── named pipe ── obskure.exe ── vault.obsk
no passwords                     relay, no keys                    holds the key   encrypted
```

| | |
| --- | --- |
| Vault | XChaCha20-Poly1305. The key needs your master password (Argon2id, 256 MiB) and a secret sealed by this computer's TPM. |
| Opening | Master password, this computer, then a 6-digit authenticator code. |
| New computer | Master password and the 32-character recovery key. |
| Browser | The extension stores no passwords. A page only gets the login saved for its own address, after the app checks that address. |
| While open | Keys in locked memory, wiped on lock. The window is hidden from screen capture. Copied passwords stay out of clipboard history and are cleared. |
| Network | None. Updates come through `gh` or `curl.exe` and must carry a valid signature. |

Malware running as admin while the vault is open can still read it, as with any password manager. [SECURITY.md](SECURITY.md) lists what Obskure defends against and what it cannot.

## Screenshots

| | |
| --- | --- |
| ![Locked](docs/images/app-locked.png) | ![Health](docs/images/app-health.png) |
| ![Generator](docs/images/app-generator.png) | ![Browser settings](docs/images/app-browser.png) |

<p align="center">
  <img src="docs/images/popup-site.png" alt="Extension popup" width="280">
  &nbsp;
  <img src="docs/images/popup-locked.png" alt="Extension popup, locked" width="280">
</p>

## Build from source

You need Windows 10 or 11 (x64), [Rust](https://rustup.rs) stable with the MSVC toolchain, [Bun](https://bun.sh) 1.3.8 and [Node](https://nodejs.org) 22.12 or newer, which the Tauri CLI and Vite run on.

```sh
bun install
bun run tauri dev                    # debug build, keeps its data in %APPDATA%\Obskure Dev
bun run tauri build --bundles nsis   # installer in target/release/bundle/nsis
```

| Task | Command |
| --- | --- |
| Tests | `bun test` and `cargo test --workspace` |
| Type checks | `bun run typecheck` |
| Network guard | `bun scripts/guard.mjs` |
| Icons | `bun scripts/icons.mjs` |
| Images in this file | `node scripts/screenshots.mjs` |

Releases and the update channels: [docs/RELEASES.md](docs/RELEASES.md). Design and protocol: [docs](docs).

## License

[MIT](LICENSE)
