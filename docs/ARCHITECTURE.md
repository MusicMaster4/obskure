# Architecture

## Pieces

| Path | What it is |
| --- | --- |
| `crates/core` | `obskure-core`: vault format, crypto, TOTP, generator, strength, domain matching, import, update verification. Pure library: no I/O beyond the vault file, no OS APIs except behind the `DeviceKey` trait, no UI. Builds and tests on Linux too. |
| `crates/bridge` | `obskure-bridge`: framing, handshake and session encryption between extension and app. |
| `crates/host` | `obskure-host.exe`: the native messaging host Chrome starts. A relay between stdio and the app's named pipe. Holds no keys and reads no secrets. |
| `app/src-tauri` | `obskure.exe`: the only process that ever holds the vault key. |
| `app/src` | React UI. |
| `android` | Read-only native Android app. The vault key never leaves the PC. |
| `extension` | Manifest V3 extension. Stores no passwords. |
| `packages/ui` | Tokens, fonts, moon, shared components. |

## What it defends against

1. **Stolen files.** Someone copies the vault, the backups, the whole disk. The normal device and recovery slots need a second secret. A trusted PC also holds a separate device-bound ticket. See SECURITY.md for limits.
2. **Known master password.** Shoulder surfing, a keylogger, reuse. Without this computer's TPM or the recovery key, the vault stays closed. Outside a trusted session the app also checks an authenticator code.
3. **Hostile web pages.** A page only ever receives the login saved for its own address, after the app itself checked the address.
4. **Other programs on this computer, without admin rights.** They cannot replace the app or the extension (Program Files), read the memory of the app or of the processes that draw its window (process DACLs), or capture the window (content protection). Locking ends the processes that draw the window, so what they showed goes with them.

## What it cannot defend against

Malware running as admin, or as the user with enough patience, while the vault is unlocked. No password manager can. The authenticator code is a gate enforced by the app, not part of the encryption: a rolling code cannot be a key. These limits are stated plainly in `SECURITY.md`.

## Keys

```
master password --NFKC--> Argon2id(m=256 MiB, t=3, p=4, salt 32B) = PK (32B)

device slot    KEK = HKDF-SHA256(ikm = PK || device_secret, salt = vault_id, info = "obskure/v1/device")
recovery slot  KEK = HKDF-SHA256(ikm = PK || recovery_key,  salt = vault_id, info = "obskure/v1/recovery")

each slot      wrapped = XChaCha20-Poly1305(KEK, nonce24, VK, aad = slot aad)
payload        XChaCha20-Poly1305(VK, nonce24, padded JSON, aad = exact header bytes)
```

- `VK`: random 256-bit vault key. Every save uses a fresh random nonce.
- `device_secret`: random 256 bits, sealed by a non-exportable RSA-2048 key in the TPM (`Microsoft Platform Crypto Provider`, OAEP-SHA256). If the computer has no TPM, sealed with DPAPI (user scope) and the UI says "Windows" instead of "TPM". A TPM that is only busy never causes a silent downgrade: a vault sealed by the TPM waits for the TPM.
- `recovery_key`: random 160 bits, shown once as 8 groups of 4 Crockford base32 characters. Opens the vault on any computer together with the master password. Kept inside the encrypted payload so the recovery slot can be rebuilt when the password changes.
- Changing the master password or the recovery key replaces `VK`, the salt, the device secret and every slot. Restoring does the same but keeps the salt, since the password stays.
- KDF parameters from a file are rejected below m=64 MiB, t=2, p=1 and above m=1 GiB, t=16, p=16.

## File

`%APPDATA%\Obskure\vault.obsk`

```
"OBSKURE1"            8 bytes
header length         u32 LE, max 64 KiB
header                UTF-8 JSON
payload               ciphertext to end of file, max 64 MiB
```

Header: `{ v, vault_id, kdf: {alg, m, t, p, salt}, slots: [{type: "device", id, provider: "tpm"|"dpapi", sealed, nonce, wrapped}, {type: "recovery", nonce, wrapped}], nonce }`. Binary values are base64. The payload is padded to a multiple of 4 KiB so size reveals little.

Writes are atomic: write a temp file in the same folder, flush, verify by reopening and decrypting, then replace. Before each replace the previous file is copied to `backups\`, keeping the newest 20 and one per day for 30 days. Backups of this vault under another salt would still open with an old password or recovery key, so they are deleted after a key change, again after every save until none is left, and on every unlock. They are known by their header, never by name or date.

Payload: `{ items, totp: {secret, last_step}, recovery_key, pairings, settings, generated: [{id, host, password, created_at}], created_at, updated_at }`. Fields added later open with defaults in older vaults.

Item: `{ id, kind: "login"|"note", title, username, password, urls, totp, notes, favorite, created_at, updated_at, password_updated_at, deleted_at, auto_saved_at, history: [{password, replaced_at}] }`. History keeps 10. Deleted items are purged after 30 days.

`%APPDATA%\Obskure\settings.json` holds only what is needed while locked and is not sensitive: `launchAtLogin`, `autoUpdate`. The idle and reveal policies live in the encrypted payload. Trust and phone pairing have separate device-bound files.

## Opening the vault

1. `unlock(password)`: Argon2id, unseal the device secret, unwrap, decrypt into the locked-memory store. Phase becomes `code`. The UI learns nothing about the items yet.
2. `verify_code(code)`: RFC 6238, SHA-1, 6 digits, 30 s, one step of drift either way, constant time, each step usable once (`last_step` is saved). Five wrong codes return to step 1. The `code` phase expires after 2 minutes.
3. Failed passwords and codes count together. Beyond 5 they wait 5, 15, 60, then 300 seconds. Only a completed unlock clears the count.
4. If `last_step` cannot be written (disk full, file held open), the vault still opens, keeps the step in memory and reports `saveFailed`. Nobody is kept out of their passwords by a disk.

Lost phone or new computer: `recover_begin(path?, password, recoveryKey)` opens the recovery slot, then a new authenticator must be set up before the vault opens. The device slot is rebuilt for the current machine.

## Trusted PC

After both factors, the checked trust option creates `vault.ticket` beside the vault. It is excluded from exports. Its 80 bytes are the issue time (u64 LE milliseconds), 24 random nonce bytes and the vault key sealed with XChaCha20-Poly1305. The issue time is authenticated data. The wrapping key comes from HKDF-SHA256 of the unsealed device secret with vault ID salt and `obskure/v1/trusted-pc` context.

On launch and after a Windows session lock the ticker checks WTS for an active, unlocked session before and after opening. It rejects future or expired tickets and uses a fixed 30-day deadline. Automatic opening grants no recent authenticator code. Manual lock, the browser guard and account changes discard the local ticket. This is an app-enforced lifetime. Someone running as the user who copies the ticket and accesses the device key can ignore it.

## In memory

- `VK` and a per-session memory key sit in pages held by `VirtualLock`, wiped on lock.
- Passwords, notes, TOTP secrets and history stay encrypted in memory under the session key and are decrypted one at a time into `Zeroizing` buffers.
- Windows lock, disconnect, quit and explicit lock wipe open vault state. Sleep itself does not. Without trust the idle timer applies. A browser requesting over 10 different logins in 5 minutes triggers a hard lock.
- The global allocator wipes every block it frees, so strings our code handled on the way to and from the page leave nothing behind. Buffers WebView2 allocates itself are not covered.

## Process hardening (release builds)

- Clear `WEBVIEW2_*` environment variables before the WebView starts, so nothing can switch on remote debugging. Refuse to start the WebView if a WebView2 policy key adds browser arguments.
- **The window dies with the lock.** Locking destroys the WebView and waits for its processes to end, then builds a fresh one for the lock screen (or none while in the tray). The renderer is the one place the master password and shown secrets pass through that we cannot wipe.
- Every WebView2 process gets the same DACL as the app as soon as it exists, before anything can be typed.
- Crashes: a panic or an unhandled exception ends the process at once, before Windows Error Reporting sees it. The app is excluded from WER, and its key pages are registered as excluded memory for WER dumps. WebView2 crash reports stay local, and its `Crashpad` folder is replaced by a file so the handler has nowhere to write.
- Process DACL denies `PROCESS_VM_READ`, `VM_WRITE`, `VM_OPERATION`, `CREATE_THREAD`, `DUP_HANDLE`, `WRITE_DAC` and `WRITE_OWNER` to other processes of the same user, and the thread rights that would get around it. Mitigation policies: no remote images, no legacy extension points. `SetDefaultDllDirectories` to system and app folder.
- Window is excluded from screen capture. DevTools and the context menu are off.
- WebView: incognito, strict CSP (`default-src 'none'`), navigation handler that blocks everything but the app origin, and a dead proxy so the renderer could not reach the network even if something asked it to.
- Clipboard: written from Rust with the "exclude from history", "exclude from cloud" and "exclude from monitors" formats, cleared after `clipboardSeconds` and on lock, only if it still holds our value; 0 means never.
- Debug builds skip capture exclusion, the environment cleanup and the WER exclusion so they can be tested. They use `%APPDATA%\Obskure Dev` (or `OBSKURE_DATA_DIR`), the pipe name `obskure-dev`, and never touch the real vault. Release builds ignore `OBSKURE_*`.

## Install and update

- NSIS, per machine, `C:\Program Files\Obskure`. Same-user programs cannot modify it. Windows asks once per install.
- Installed files: `obskure.exe`, `obskure-host.exe`, `com.obskure.host.json` (relative path to the host), `extension\` (the unpacked extension Chrome loads).
- The installer registers the native host in `HKLM` for Chrome, Edge, Brave, Chromium and Vivaldi. A release app deletes an `HKCU` registration with our name at startup, since it would shadow ours.
- Before copying files the installer closes the app, stops `obskure-host.exe` and renames it out of the way, so Chrome restarting it can never block an update.
- **One update moves both.** After an update the app tells the extension which version is on disk. If it differs from the running one, the extension calls `chrome.runtime.reload()` and picks up the new files. It tries once per version.

Channels work like Duckweed: `main` publishes `X.Y.Z` marked latest, `testing` publishes `X.Y.Z-testing.N` as a prerelease and refreshes the permanent `channel-testing` prerelease. A build only knows its own channel.

The optional phone link is the only app socket (docs/PROTOCOL.md). For Windows updates the app runs `gh` (absolute path, never the current folder), which also makes private repositories work with the login already on this computer, or `curl.exe` when `gh` is missing. The only trust anchor is a minisign public key compiled into the app:

1. Fetch `release.json` and `release.json.sig` for the channel. Verify the signature.
2. Require same channel and a strictly newer version, so an old signed release cannot be replayed.
3. Fetch the installer named in the manifest, check size and SHA-256 with the file held open and not writable by others, then launch it (`/P /R`), lock and quit.

`release.json`: `{ "version", "channel", "tag", "notes", "pub_date", "installer": { "name", "size", "sha256" } }`.

New manifests also describe the signed APK in `android` with the same name, size and SHA-256 fields. See docs/RELEASES.md for Android installation.

The Windows app checks at start and every 6 hours when `autoUpdate` is on. It only installs on click.
