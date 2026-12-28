<p align="center"><img src="docs/images/banner.png" alt="Obskure" width="100%"></p>

A Windows password manager with a Chrome extension and an optional Android reader. The vault lives on your PC. Link one phone over Tailscale to keep an encrypted offline copy of your current logins.

<p align="center"><img src="docs/images/app-vault.png" alt="The vault" width="100%"></p>

## Download

| Channel | Who it is for | Installer |
| --- | --- | --- |
| Stable | Everyone | [Latest release](https://github.com/MusicMaster4/obskure/releases/latest) |
| Beta | Trying new builds early | [obskure-testing-setup.exe](https://github.com/MusicMaster4/obskure/releases/download/channel-testing/obskure-testing-setup.exe) |

Windows 10 or 11, 64-bit. Download the [Android beta](https://github.com/MusicMaster4/obskure/releases/download/channel-testing/obskure-testing.apk) for Android 11 or later. Stable Android builds start with the next stable Windows release. Each install updates only from its own channel, and the extension updates with the app.

## Install

1. Run the installer. Windows asks once, and Obskure goes to `C:\Program Files\Obskure`.
2. Open Obskure and create the vault: master password, authenticator, recovery key.
3. Connect Chrome: in `chrome://extensions` turn on Developer mode, choose **Load unpacked** and pick `C:\Program Files\Obskure\extension`. Compare the code the extension shows and click **Allow** in the app.

The app walks you through step 3 with buttons that do it. In Edge, Brave, Chromium or Vivaldi, load the same folder. Each release also carries the extension as `obskure-extension.zip`.

## Personal PC

Leave **Trust this PC for 30 days** checked when you unlock with your password and code. Windows sign-in reopens the vault until the date shown under **Settings > Security**. Sleep does not lock it. Anyone using that Windows account can autofill during this time. Uncheck it on a shared PC to keep the idle timer. **Lock now** ends trust immediately.

Keep **Ask for the code again** at **After 5 min**, or choose **Every time** to protect each reveal and copy. Automatic reopening never counts as a fresh code.

## Android

1. Install Tailscale and sign in to the same tailnet on both devices. Allow TCP 45893 from the phone to the PC in your tailnet and Windows firewall. Keep the PC app running.
2. On the unlocked PC, open **Settings > Security > Link phone**. Enter your master password and a fresh authenticator code. Select **Show QR code**.
3. On Android, tap **Scan QR code**, allow camera access and scan the PC screen. Confirm with your screen lock or strong biometric. Keep the code private. It works once for up to two minutes.
4. Check the saved date on the phone. **Sync now** refreshes the copy when the PC vault is open. Open the Android app after changes. It syncs on unlock and while the list is open. The last successful copy works without the PC.

Use the latest app on both devices for QR pairing. Existing links keep working. If a link was interrupted and the PC shows **Linked phone** but the phone still asks to scan, choose **Unlink** on the PC and start again.

**Lock now** locks this device first. The other device locks on the next authenticated contact. An offline device cannot receive a lock until it reconnects. The phone already locks when it leaves the foreground. **Unlink** stops future copies. **Remove this copy** deletes the phone's local copy. A key change or recovery requires a new link.

The phone holds current passwords, usernames, titles and first hosts. Keep an encrypted vault backup and your recovery key for a full restore. The phone cannot restore the desktop vault.

## In the browser

- **One-click signup.** On a signup page a bar offers your default email (Settings, Browser). One click, or `Alt+L`, fills it and a strong password.
- **Automatic saving.** A new login you sign in or sign up with on an `https` page is saved for that site at once, and the page says "Saved" with Undo. A changed password is saved at once when Obskure made it; otherwise the page asks. Turn it off to be asked every time.
- **Filling.** A page only gets the login saved for its own address. When exactly one matches the exact address of an `https` page, it is filled as the page opens. Nothing is ever submitted.

<p align="center"><img src="docs/images/page-signup.png" alt="The signup bar on a page" width="100%"></p>

## Security

```
extension ── native messaging ── obskure-host.exe ── named pipe ── obskure.exe ── vault.obsk
no passwords                     relay, no keys                    holds the key   encrypted
```

| | |
| --- | --- |
| Vault | XChaCha20-Poly1305. The normal device slot uses your password (Argon2id, 256 MiB) and a device secret sealed by TPM or Windows DPAPI. |
| Opening | Password and authenticator code, or an unexpired local ticket on a trusted PC. |
| New computer | Master password and the 32-character recovery key. |
| Browser | The extension stores no passwords. A page only gets the login saved for its own address, after the app checks that address. More than 10 different logins in 5 minutes locks the app. |
| While open | Keys in locked memory, wiped on lock. Locking also closes the window and ends the processes that drew it. The window is hidden from screen capture. Copied passwords stay out of clipboard history and are cleared, unless you turn clearing off. |
| Network | Optional phone link over Tailscale. Windows updates use `gh` or `curl.exe`. Android opens its channel in the system browser. |

Malware running as admin while the vault is open can still read it, as with any password manager. Other programs running as you cannot read the app's memory, but they can use this computer's TPM key: a local trust ticket or your master password can let them open the vault without the code. [SECURITY.md](SECURITY.md) lists what Obskure defends against and what it cannot.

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
| Tests | `bun test` and `cargo test --workspace --features obskure/test-support` |
| End to end | `node app/tests/e2e/run.mjs`, `node app/tests/e2e/real.mjs`, `node extension/tests/e2e/run.mjs` |
| Type checks | `bun run typecheck` |
| Network guard | `bun scripts/guard.mjs` |
| Icons | `bun scripts/icons.mjs` |
| Images in this file | `node scripts/screenshots.mjs` |

Releases and the update channels: [docs/RELEASES.md](docs/RELEASES.md). Design and protocol: [docs](docs).

## License

[MIT](LICENSE)
