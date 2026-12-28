# Extension protocol, v1

```
content script <-> service worker <-> obskure-host.exe <-> obskure.exe
             runtime messages   native messaging     named pipe
```

Extension id: fixed by `key` in the manifest. Host name: `com.obskure.host`.

## Framing

32-bit little-endian length, then UTF-8 JSON. Max 1 MiB in either direction. The same framing on stdio and on the pipe.

Pipe: `\\.\pipe\obskure.v1.<first 16 hex of SHA-256(user SID)>` (`obskure-dev.v1...` in debug builds). First instance only, remote clients rejected, DACL for the current user. The app checks that the client image is the `obskure-host.exe` beside it (skipped in debug).

The host sends one frame first: `{"host":1,"browser":"chrome","origin":"chrome-extension://<id>/"}`. After that it copies frames without reading them. If the app is not running, the host starts `obskure.exe --background` from its own folder and retries for 10 s, then answers `{"t":"offline"}` and exits.

## Before the session

All binary values are base64. `H` is SHA-256. Curve is P-256, public keys uncompressed (65 bytes).

| From | Frame | Notes |
| --- | --- | --- |
| ext | `{t:"hello", v:1, ext:"1.0.4", id?, nonce}` | `id` when paired. `ext` is `version_name`. |
| app | `{t:"locked", app, ext}` | Vault closed. `ext` is the version on disk. Sent instead of anything else while locked. |
| ext | `{t:"open"}` | Allowed at any time: bring the app to the front. |
| app | `{t:"ready"}` | Vault just opened. Extension starts again at `hello`. |
| app | `{t:"unpaired", app, ext}` | Unknown or missing `id`. |
| app | `{t:"quit"}` | In any state, just before the owner quits the app. The extension stays disconnected, and does not start the app again, until the owner clicks something of ours or the browser restarts. |

Pairing, only after a click in the extension:

1. ext: `{t:"pair", commit}` with `commit = H(pubE || nonceE)`
2. app: `{t:"pair_key", pub: pubA, nonce: nonceA}`
3. ext: `{t:"pair_open", pub: pubE, nonce: nonceE}`. The app checks the commitment.
4. Both compute `T = H("obskure pair v1" || pubE || nonceE || pubA || nonceA)`, `K = HKDF(ECDH, salt = T, info = "obskure/v1/pair")` and show the code `u32be(T[0..4]) mod 1000000` as `123 456`.
5. The user compares the codes and clicks Allow in the app. app: `{t:"paired", id}` or `{t:"denied"}`. A request lives 2 minutes, one at a time.

Known pairing:

1. app, after `hello`: `{t:"challenge", nonce: nonceA, mac}` with `mac = HMAC(K, "app" || nonceE || nonceA)`
2. ext: `{t:"proof", mac}` with `mac = HMAC(K, "ext" || nonceE || nonceA)`
3. Session keys: `HKDF(K, salt = nonceE || nonceA, info = "obskure/v1/e2a")` and `".../a2e"`. app: `{t:"session"}`

Any failure closes the connection. `K` lives in the vault on one side and in `chrome.storage.local` on the other. It proves which extension is asking. It is not what protects the vault.

## Session

`{t:"m", d}` where `d = AES-256-GCM(key, nonce = 4 zero bytes || u64be counter, inner JSON)`. Counters start at 0 per direction and must be exact.

Request `{i, op, ...}`, reply `{i, ok:true, ...}` or `{i, ok:false, error}`. `error` is one of `locked`, `not_found`, `mismatch`, `insecure`, `invalid`, `busy`.

| op | in | out |
| --- | --- | --- |
| `status` | | `{version, ext, count, autofill}` |
| `match` | `url` | `{items:[{id,title,username,otp,exact}]}`, exact first, then most recently used |
| `fill` | `id, url` | `{username, password, otp?}`. The app checks `url` against the item again. |
| `otp` | `id, url` | `{code, remaining}` |
| `check` | `url, username, password` | `{action:"none"\|"save"\|"update", id?, title, auto}`. `auto`: save without asking. |
| `save` | `url, title, username, password, id?, auto?` | `{id}`. With `auto` the app checks its own rules again and answers `busy` when they do not hold; the extension then asks. |
| `undo` | `id` | `{}`. Only an item this connection saved with `auto` in the last 2 minutes, unchanged since and with no lock in between: a new login is removed for good, a changed password goes back. Otherwise `invalid`. The app remembers the last 16 such saves per connection. |
| `generate` | `length?, symbols?, url?` | `{password}`. With `url` it is also kept in the recent passwords for that host. |
| `keep` | `url, password` | `{}`. A password this connection generated without `url` (the last 8, each once) goes into the page: kept in the recent passwords for that host. Any other password is `invalid`. |
| `emails` | `url` | `{default, emails}`. `default` is the address from Settings or null. `emails` are the addresses most used in the vault, at most 4, without the default. |
| `search` | `q` | `{items:[{id,title,username,host,otp}]}`, max 50, `q:""` lists recent |
| `copy` | `id, field:"username"\|"password"\|"otp"` | `{seconds}`, 0 when it is not cleared. The app writes the clipboard, the extension never sees the value. A password follows the "Ask for the code again" setting. |
| `open` | `id?` | `{}` |
| `lock` | | `{}` |

Pushes: `{ev:"locked"}` (then the connection returns to `hello`), `{ev:"items"}`, `{ev:"update", ext}`.

## Address rules

- `url` always comes from `sender.url` in the service worker, never from page content.
- `https` only. `http` works for `localhost`, loopback addresses, and items whose own saved address is `http`.
- `exact`: same host ignoring a leading `www.`, same port. Otherwise the same registrable domain by the Public Suffix List, private section included, so `a.github.io` never matches `b.github.io`. IP addresses and single-label hosts match exactly or not at all.
- Filling on page load needs: `exact`, top frame, `https`, exactly one match, a visible field in a tab on screen, and `autofill` on. Never submits. Everything else needs a click.
- Inside an iframe only a click fills, and the iframe's own address must match.
- Handing out more than 10 different logins (`fill`, `otp`, `copy` of a password or code) in 5 minutes is not something a person does. The app locks itself and says why.

## Saving rules, decided by the app

- `auto` is true only when "Save logins automatically" is on, the page is `https` or loopback, fewer than 10 automatic saves happened in the last 10 minutes, and one of these holds: the login is new; the item matches the page exactly and the new password was generated by Obskure for that host in the last 30 days; the item matches the page exactly and was itself saved with `auto` in the last 10 minutes.
- A save taken back with `undo` still counts towards the 10.
- An item saved from the browser always belongs to the host the request came from.

## Android link v1

Optional and independent of the extension. Windows uses the installed Tailscale CLI to find its IPv4 address and listens only on that address, TCP 45893, while linked or offering a QR invitation. Both sides restrict addresses to 100.64.0.0/10. Android requires a VPN. Messages require the key for the current stage.

Linking requires a password and fresh TOTP. The PC displays `OBSKURE:LINK:1:<IPv4>:<token>` as a QR code. The token encodes 20 random bytes as 32 uppercase Crockford symbols without separators. HMAC-SHA256 keyed by those bytes with ASCII labels `invite-auth` and `invite-wrap` yields the invitation authentication and wrapping keys. The invitation stays in memory and expires after two minutes. The PC cancels it on closing the form or locking. Android scans locally and requires user authentication before claiming. The invitation key permits only a pairing request, once.

After authenticating the claim, Windows derives a separate 20-byte link secret by HKDF-SHA256 from VK, random 16-byte link ID and context `obskure/phone/v1`. HMAC-SHA256 of `auth` and `copy` keyed by those 20 bytes yields two independent keys. Windows stores the ID and device-sealed auth key in `vault.link`. Android wraps both keys separately in Keystore. The copy key requires user authentication, with a 30-second OS authorization window. The app requests authentication every time it opens a copy.

One exchange per connection, all integers big endian. Windows sends 32 random challenge bytes. Android sends a 17-byte request followed by HMAC-SHA256(auth, `request` || challenge || request). The first byte is poll (1), sync (2), lock PC (3), acknowledge phone lock (4), version (5) or pair (6). The rest is random except for acknowledgments, which echo the lock token. Windows verifies before acting. It returns a u32 length, the reply and HMAC-SHA256(auth, `response` || challenge || request || reply). The client authenticates before acting.

Replies start with OK (0), lock phone (1 plus a 16-byte random token), encrypted copy (2), vault unavailable (3), release (4 plus the PC's version or signed update offer) or paired (5). Manual PC lock saves a pending token until acknowledged. Android checks roughly every 1.5 seconds while unlocked, locks on pause and retries undelivered PC locks with JobScheduler. A lock request never authorizes opening a vault.

The pair request and reply use the invitation authentication key for both HMACs. The paired reply contains the 20-byte link secret encrypted with AES-256-GCM under the invitation wrapping key (12-byte random nonce, 20-byte ciphertext, 16-byte tag), then an encrypted copy in the same format as sync. Only the established link works for subsequent operations. If the reply is lost, unlink on the PC and start over.

A sync while the PC is unlocked returns a fresh 12-byte nonce followed by AES-256-GCM ciphertext and a 16-byte tag under the copy key. Plaintext is capped at 16 MiB. It contains a u64 export time in milliseconds, a u32 count and four UTF-8 fields per live password (title, username, first host and password), each prefixed by a u32 byte length. Android verifies before replacing its private file atomically. Only explicitly showing a password puts it in a text view. Sync is one way, on open, periodically on the list and by request. No remote wipe or delivery guarantee while offline.
