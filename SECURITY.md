# Security

## Reporting a problem

Tell the owner privately, with a draft security advisory on this repository or a direct message. Please do not open a regular issue for it. Include the version (Settings, Updates) and the steps to reproduce.

## How the vault is protected

```
master password ── Argon2id (256 MiB, t=3, p=4) ──┐
                                                  ├── HKDF ── unwraps the vault key
device secret (TPM), or the recovery key ─────────┘

vault key ── XChaCha20-Poly1305 ── vault.obsk
```

- The vault key is random, 256 bits. The device secret is random, 256 bits, sealed by a non-exportable TPM key that belongs to your Windows account. The recovery key is random, 160 bits, shown once.
- Every save uses a fresh nonce. The new file is read back from disk and decrypted before it replaces the old one, and the previous file goes to `backups\` (the newest 20, and the newest of each of the last 30 days). Changing the master password or the recovery key deletes the backups, since they would still open with the old keys; a backup another program holds open at that moment can stay behind. The encrypted part is padded to a multiple of 4 KiB.
- After the password, the app asks for a 6-digit authenticator code (RFC 6238). Each code works once, and 5 wrong codes end the attempt. Failed passwords beyond 5 wait 5 seconds, then 15, 60 and 300. That count is kept in memory, so restarting the app starts it again.
- Once open, the keys sit in locked memory pages, and passwords, notes and authenticator keys stay sealed in memory under a per-session key until one is needed. Titles, usernames and addresses are plain text in memory while the vault is open.
- Showing a password, a note, an authenticator key or password history, or copying a password or a note, asks for a code as the "Ask for the code again" setting says: every time, within five minutes of the last code, or only at unlock. Making that setting less strict takes a code entered within the last minute. Filling a login in the browser never asks for a code.
- Locking wipes the keys and the sealed secrets, ends a code step, and clears a password the app put on the clipboard. The vault locks after 10 minutes without input (1 to 240), when Windows locks or the session disconnects, when Windows reports that it is going to sleep, from the tray, and on quit.

The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), the browser protocol in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## What it defends against

| Threat | What happens |
| --- | --- |
| Someone copies the vault, the backups or the whole disk | They get ciphertext that needs a 256-bit secret they do not have: the device secret, which only this computer's TPM can unseal, or the recovery key. The master password alone is not enough. With the DPAPI fallback (below), a copy of the disk plus your Windows password is enough to unseal the device secret. |
| Someone learns the master password | Without this computer or the recovery key the vault stays closed. In front of this computer, the app still asks for the authenticator code, which the app enforces but cannot make part of the encryption (below). |
| A hostile web page | It only receives the login saved for its own address, after the app itself checks the address against the item's addresses. Filling on page load is off by default; when it is on, it needs a single exact match, the top frame and `https`. Nothing is ever submitted. |
| Another program running as you, without admin rights, against `obskure.exe` | It cannot replace the app, the host or the extension files (Program Files). It cannot open `obskure.exe` to read or write its memory, start a thread in it, read or change its threads' registers, or copy its handles (process and thread DACLs). It can still end or suspend it. It cannot capture the window (excluded from capture), make `obskure.exe` load images from network or low-integrity locations, or pass arguments to the WebView through `WEBVIEW2_*` environment variables (cleared at startup). A WebView2 policy that adds browser arguments makes the app refuse to start. What such a program can still do is listed below, and it is a lot. |
| An old or altered update | Updates are signed with minisign. The app refuses another channel and anything not strictly newer, and checks the installer's size and SHA-256 before running it. It installs only on click. The download itself, by `gh` or `curl.exe`, is not trusted; only the signature is. |

## What it cannot defend against

- **Malware running as admin.** It can read everything the app can.
- **Other programs running as you.** Windows trusts them with much of what you can do. The DACL protects `obskure.exe` only:
  - The WebView2 processes that draw the window run as you without that protection. Any program running as you can read their memory, which holds text the window showed or sent: the master password you typed, values you revealed, titles and usernames. Locking clears the screen, not that memory. In a test, the master password typed at unlock and a password revealed once were both still in the WebView's memory after locking; garbage collection reduced the copies but did not remove them. They can stay there until the app quits, and the app keeps running in the tray.
  - The TPM key that seals the device secret belongs to your Windows account, and any program running as you can use it. With the vault file and the master password (from the WebView's memory, or from a keylogger) it can open the vault without the authenticator code, even while the app is locked.
  - It can read what the window shows and click in it through UI Automation.
  - The pairing key the extension uses is stored unencrypted in Chrome's profile folder. A program that copies it can start `obskure-host.exe` and talk to the app as the extension. While the vault is open it can then list logins and receive their passwords and current codes, since filling never asks for a code.
  - A copied password can be read by any program until it is cleared: after the clipboard time (10 to 120 seconds), on lock, or on quit. If the app is killed or crashes first, it stays on the clipboard.
  - It can keep the app from starting by taking its single-instance name, or keep the extension out by holding the app's pipe connections.
- **The authenticator code is not encryption.** A rolling code cannot be a key. Someone who knows your master password and can run programs as you on this computer can open the vault without the code. Someone at the open vault who knows the master password can also replace the authenticator in Settings without the old code.
- **No TPM.** Without a usable TPM when the vault is created, the device secret is sealed with Windows DPAPI instead, the vault stays on DPAPI, and the app says "Windows" where it would say "TPM". Anyone who can sign in as you, or has a copy of the disk and your Windows password, can unseal it. The extra entropy the app gives DPAPI is a public constant.
- **A lost TPM key.** If the TPM is cleared, the computer is replaced, or the key is deleted, the device secret cannot be unsealed. Only the master password together with the recovery key opens the vault, which then seals a new device secret. If the TPM only fails for a moment at startup, the app also asks for the recovery key, and the new device secret is then sealed with DPAPI.
- **Losing both the master password and the recovery key.** Nobody can reset either. The vault cannot be opened.
- **A compromised browser or site.** When you fill a login, the browser and that page receive it, as with any password manager. A page on the right address that runs hostile script gets the login for that address.
- **Memory dumps, crash reports, the page file and hibernation.** A dump of the app taken while the vault is open contains what is needed to read it, and a dump of a WebView process can contain what the window showed, even after locking. Release builds stop at once on any internal error, which hands the process to Windows Error Reporting: depending on Windows settings it can write a dump to disk (for example to `%LOCALAPPDATA%\CrashDumps` when LocalDumps is turned on) or send a report to Microsoft. Memory that is not locked can reach the page file; hibernation writes all memory to disk.
- **Printing.** Printing the recovery key sends it through the Windows print spooler. A printer or queue set to keep printed documents keeps a copy.
- **Two copies at once.** The app runs once per Windows session. If the same account is signed in twice, for example at the screen and over Remote Desktop, each session can run its own copy, and one copy's save can overwrite the other's changes.
- **Debug builds.** They read test settings from environment variables, skip the environment cleanup, capture exclusion and the check that the pipe client is the installed host, can open a DevTools port, and use a separate vault in `%APPDATA%\Obskure Dev`. Use release builds for real data.
- **The signing key.** Whoever holds the release signing key and its password can publish an update the app accepts. It is kept outside the repository and used only in the publish step of the release workflow.

## Network

Obskure contains no networking code. CI fails if a known HTTP, TLS, WebSocket, DNS or telemetry crate enters the build, or if the web code or its built files call the network (`scripts/guard.mjs`). The WebView runs with a strict CSP and a dead proxy. To update, the app runs `gh` or `curl.exe` as a separate process. The installer downloads Microsoft's WebView2 runtime only if Windows does not have it.
