# Obskure

Offline password manager: a Tauri 2 desktop app (Windows) that owns the vault, and a thin Chrome extension that asks it for logins.

Read before changing anything: `docs/ARCHITECTURE.md` (security design, crates, file format), `docs/PROTOCOL.md` (extension to app), `docs/DESIGN.md` (look and wording), `app/src/lib/api.ts` (UI to backend contract).

- Everything in the app is written in English, in as few words as possible.
- No em dashes anywhere, including comments and docs.
- No glow on UI elements.
- No networking code. No crate or package that opens a socket, no `fetch`, no remote asset. Updates go through the GitHub CLI or curl as child processes.
- Secrets never reach logs, error messages, `Debug` output, localStorage or the page. Passwords cross into the WebView only on an explicit reveal.
- Security claims in docs must be true and scoped. Never write "100% secure" or "unhackable".
- Only `main` (stable) and `testing` (beta) publish releases. Do day-to-day work on `testing`.
