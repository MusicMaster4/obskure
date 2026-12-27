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

- The vault key is random, 256 bits. The device secret is random, 256 bits, sealed by a non-exportable TPM key. The recovery key is random, 160 bits, shown once.
- Every save uses a fresh nonce, is verified by reopening, and keeps the previous file in `backups\`. The encrypted part is padded to a multiple of 4 KiB.
- After the password, the app asks for a 6-digit authenticator code (RFC 6238). Each code works once. Failed passwords beyond 5 wait longer each time, up to 5 minutes.
- Once open, keys sit in locked memory and secrets stay encrypted in memory until one is needed. Locking wipes them: after 10 minutes without input (adjustable), when Windows locks, on sleep, from the tray, on quit.

The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), the browser protocol in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## What it defends against

| Threat | What happens |
| --- | --- |
| Someone copies the vault, the backups or the whole disk | They get ciphertext that needs a 256-bit secret they do not have. The master password alone is not enough. |
| Someone learns the master password | Without this computer's TPM or the recovery key the vault stays closed. In front of this computer, the app still asks for the authenticator code. |
| A hostile web page | It only receives the login saved for its own address, after the app itself checks the address. Autofill on page load needs an exact match on `https`, and nothing is ever submitted. |
| Another program running as you, without admin rights | It cannot replace the app or the extension (Program Files), read the app's memory (process DACL), capture its window (excluded from capture), or talk to the app as the extension (pairing with a code you compare). |
| An old or altered update | Updates are signed with minisign. The app refuses another channel and anything not strictly newer, and checks the installer's size and SHA-256 before running it. It installs only on click. |

## What it cannot defend against

- **Malware running as admin, or as you with enough patience, while the vault is open.** It can read what you read. No password manager can stop that.
- **The authenticator code is not encryption.** A rolling code cannot be a key. Someone who knows your master password and can run code on this computer as you can open the vault without the code.
- **No TPM.** Without a usable TPM the device secret is sealed with Windows DPAPI instead, and the app says "Windows" where it would say "TPM". Anyone who can sign in as you can then unseal it.
- **Losing both the master password and the recovery key.** Nobody can reset either. The vault cannot be opened.
- **A compromised browser or site.** When you fill a login, the browser and that page receive it, as with any password manager. A page on the right address that runs hostile script gets the login for that address.
- **Memory dumps.** A dump of the app taken while the vault is open contains what is needed to read it.
- **Debug builds.** They skip capture exclusion and environment cleanup, and use a separate vault in `%APPDATA%\Obskure Dev`. Use release builds for real data.
- **The signing key.** Whoever holds the release signing key and its password can publish an update the app accepts. It is kept outside the repository and used only in the publish step of the release workflow.

## Network

Obskure contains no networking code. CI fails if a known HTTP, TLS, WebSocket, DNS or telemetry crate enters the build, or if the web code or its built files call the network (`scripts/guard.mjs`). The WebView runs with a strict CSP and a dead proxy. To update, the app runs `gh` or `curl.exe` as a separate process. The installer downloads Microsoft's WebView2 runtime only if Windows does not have it.
