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
- Every save uses a fresh nonce. The new file is read back and decrypted before it replaces the old one, and the old one goes to `backups\` (the newest 20, and the newest of each of the last 30 days). Changing the master password or the recovery key deletes the backups sealed under the old keys; one that another program holds open goes with a later save or unlock. Restoring with the recovery key keeps the backups, since they open with the same password and recovery key. The encrypted part is padded to a multiple of 4 KiB.
- After the password, the app asks for a 6-digit authenticator code (RFC 6238). Each code works once, and 5 wrong codes end the attempt. Wrong passwords and wrong codes count together: beyond 5 they wait 5 seconds, then 15, 60 and 300. Only a completed unlock clears the count. It is kept in memory, so restarting the app starts it again.
- Once open, the keys sit in locked memory pages, and passwords, notes, authenticator keys and recent passwords stay sealed in memory under a per-session key until one is needed. Titles, usernames and addresses are plain text in memory while the vault is open. What the app's own code frees is wiped.
- Showing a password, a note, an authenticator key, password history or a recent password, or copying one, asks for a code as the "Ask for the code again" setting says: every time, within five minutes of the last code, or only at unlock. Making that setting less strict takes a code entered within the last minute. Filling a login in the browser never asks for a code.
- Replacing the authenticator in Settings takes the master password and a code from the current one. Without the phone, the recovery key is the way.
- Locking wipes the keys and the sealed secrets, ends a code step, and clears a password the app put on the clipboard, unless clearing is set to Never. It also closes the window and ends the WebView2 processes that drew it; the lock screen is a new window. Windows lock, session disconnect and quit clear the open vault. Standby alone does not. A manual lock and the browser guard also end local trust. Without trust the default idle timeout is 10 minutes (1 to 240).

The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), the browser protocol in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Remembered PC

The sign-in screen offers 30 days of trust, checked by default. Anyone with access to that Windows session can use autofill. Programs running as you can unseal the device secret and use a copied ticket to obtain the vault key without either factor. The expiry and manual deletion are enforced by the app. They do not invalidate copies an attacker already made. A restored ticket, a blocked deletion or rolling back the clock can undermine revocation. Changing the master password or recovery key rotates the vault key. Leave trust off on shared computers.

## Android

The desktop prompts for the master password and a new authenticator code before displaying a single-use QR invitation. Keep it private. Anyone who can reach the PC and scan the code before you can claim the link and receive an encrypted copy with its keys. The invitation expires after two minutes. Closing the form or locking cancels an unused invitation. Android decodes the image locally.

The resulting link authorizes encrypted copies and remote locks. The phone protects its copy key with Android Keystore and requires device credentials or a strong biometric. A separate key for lock messages can be used while locked. Someone who controls Android, knows the screen lock or has access to its unlocked app can read the local passwords. Android may keep decrypted data in managed memory until collection. Capture protection does not stop every accessibility service or a compromised OS.

Locking a remote device requires communication. The PC must run Obskure and the phone needs a route to it. Pending requests can be delayed by sleep, Android job scheduling, connectivity loss, storage failures or force stop. Unlinking or changing keys cannot erase passwords already copied. Revoke exposed logins at the affected services.

## What it defends against

| Threat | What happens |
| --- | --- |
| Someone copies the vault, the backups or the whole disk | The vault file needs the device secret or recovery key as well as the password. An active local ticket and access to the device key are another way in. With the DPAPI fallback (below), a copy of the disk plus your Windows password is enough to unseal the device secret. |
| Someone learns the master password | Without this computer or the recovery key the vault stays closed. Without a trusted session, the app also asks for the authenticator code, which the app enforces but cannot make part of the encryption (below). |
| A hostile web page | It only receives the login saved for its own address, after the app checks the address against the item's addresses. Filling when a page opens is on by default and needs a single exact match, the top frame, `https` and a tab on screen. Nothing is ever submitted. A page can get a login saved only for its own address, at most 10 without asking in 10 minutes. A saved password changes without asking only when Obskure generated the new one for that site, or the login was itself saved without asking in the last 10 minutes; otherwise the page shows a question. The default email reaches a page only when you pick it in the bar or the menu, or press the shortcut. |
| An old or altered update | Windows verifies the minisign manifest. Android checks the package signature and version during installation. The Windows app refuses another channel and anything not strictly newer, and checks the installer's size and SHA-256 before running it. It installs only on click. The download itself, by `gh` or `curl.exe`, is not trusted; only the signature is. |

## Programs running on this computer

Malware running as admin can read everything the app can. No password manager can stop it.

Programs running as you, without admin rights, are the hard case: Windows trusts them with much of what you can do.

What they cannot do:

- Replace the app, the host or the extension files. They are in Program Files.
- Read or change the memory of `obskure.exe` or of the WebView2 processes that draw its window, start a thread in them, read their threads' registers, or copy their handles (process and thread DACLs).
- Capture the window. It is left out of screen capture.
- Make `obskure.exe` load images from network or low-integrity locations, or pass arguments to the WebView through `WEBVIEW2_*` environment variables (cleared at start). A WebView2 policy that adds browser arguments makes the app refuse to start.
- Talk to the app as the extension without the pairing key.

What they can do:

- Use the TPM key that seals the device secret, since it belongs to your Windows account. With the vault file and the master password (from a keylogger, say) they can open the vault without the authenticator code, even while the app is locked.
- Read what the window shows and click in it through UI Automation.
- Copy the pairing key, which is stored unencrypted in Chrome's profile folder, start `obskure-host.exe` and talk to the app as the extension. While the vault is open they can then list logins, get the password and current code for any site they name, and save or change logins (the old password stays in the item's history). Filling never asks for a code. After 10 different logins in 5 minutes, filled or copied, the app locks itself and says why; after the next unlock they can start again.
- Read a copied password until it is cleared: after the clipboard time (10 to 120 seconds), on lock, or on quit. With clearing set to Never it stays until something else is copied. If the app is killed or crashes first, it stays on the clipboard.
- Open `obskure.exe` or a WebView2 process in the moment it starts, before its DACL is set. A handle opened then keeps its access: for a WebView2 process until it ends with the next lock, for `obskure.exe` until it quits.
- End or suspend the app, keep it from starting by taking its single-instance name, or keep the extension out by holding the app's pipe connections.

## What it cannot defend against

- **The authenticator code is not encryption.** A rolling code cannot be a key. Someone who knows your master password and can run programs as you on this computer can open the vault without the code.
- **No TPM.** Without a TPM when the vault is created, the device secret is sealed with Windows DPAPI instead, the vault stays on DPAPI, and the app says "Windows" where it would say "TPM". Anyone who can sign in as you, or has a copy of the disk and your Windows password, can unseal it. The extra entropy the app gives DPAPI is a public constant. A computer with a TPM never falls back to DPAPI: a TPM that fails is tried again.
- **A lost TPM key.** If the TPM is cleared, the computer is replaced, or the key is deleted, the device secret cannot be unsealed. Only the master password together with the recovery key opens the vault, which then seals a new device secret.
- **Losing both the master password and the recovery key.** Nobody can reset either. The vault cannot be opened.
- **A compromised browser or site.** When a login is filled, the browser and that page receive it, as with any password manager. A page on the right address that runs hostile script gets the login for that address; with filling when a page opens, without a click.
- **Memory that outlives the lock.** Locking ends the WebView2 processes, but `obskure.exe` can still hold copies of text the window sent it, outside the memory it wipes. In a test, the authenticator key shown at setup and the recovery key were still in its memory after locking. Only admin or a dump reaches that memory.
- **Dumps, the page file and hibernation.** A dump of the app taken while the vault is open contains what is needed to read it. Release builds end themselves on a panic or an unhandled exception before Windows Error Reporting sees it, ask Windows to leave the app out of error reports, and leave the key pages out of the dumps it writes. A crash inside native code can still reach Windows Error Reporting, and what it then writes depends on Windows settings. WebView2's crash reports are kept on this computer, and its crash folder is replaced by a file so it has nowhere to write. Memory that is not locked can reach the page file; hibernation writes all memory to disk.
- **Printing.** Printing the recovery key sends it through the Windows print spooler. A printer or queue set to keep printed documents keeps a copy.
- **Two copies at once.** The app runs once per Windows session. If the same account is signed in twice, for example at the screen and over Remote Desktop, each session can run its own copy, and one copy's save can overwrite the other's changes.
- **Debug builds.** They read test settings from environment variables, skip the environment cleanup, capture exclusion, the error reporting exclusion and the check that the pipe client is the installed host, can open a DevTools port, and use a separate vault in `%APPDATA%\Obskure Dev`. Use release builds for real data.
- **The signing key.** Whoever holds the release signing key can publish an update the app accepts. It is kept outside the repository and used only in the publish step of the release workflow.

## Network

Only the optional phone link opens a socket in Obskure. The Windows listener binds to the Tailscale IPv4 address. The Android client requires an active VPN and a numeric address in 100.64.0.0/10. VPN and address checks alone cannot authenticate a peer. The link uses a separate challenge and MAC. Android sends update downloads to the system browser. CI fails if a known HTTP, TLS, WebSocket, DNS or telemetry crate enters the build, or if the web code or its built files call the network (`scripts/guard.mjs`). The WebView runs with a strict CSP and a dead proxy. To update, the app runs `gh` or `curl.exe` as a separate process. The installer downloads Microsoft's WebView2 runtime only if Windows does not have it.
