# Design

Obskure is a dark room with a moon in it. When the vault is closed the moon is new and everything is obscured. Opening it lets the light in and things resolve.

The bold part is **the moon and the dither**. Everything around it is quiet: flat surfaces, generous space, one accent. If something competes with the moon, remove it.

## Tokens

`packages/ui/src/tokens.css`, `fonts.css`, `base.css`, `moon.ts` are the source of truth. Use the variables, never raw hex.

- `--light` means lit: the primary action, the selected item, a focus ring, the moon. One primary button per screen.
- `--good`, `--warn`, `--bad` report a state and nothing else.
- No gradients, no glow, no blur, no glass, no shadows except one flat dark shadow under floating layers.
- Borders are 1px `--line`. Prefer a change of surface over a border.

## Type

- **Redaction** for titles and the wordmark only. It comes in grades of decay: `--display` crisp, `--display-35`, `--display-70`, `--display-100` nearly gone. Text that resolves steps 100, 70, 35, crisp, about 70 ms each. Use on the lock screen, onboarding titles and the item title, not everywhere.
- **Instrument Sans** for the interface. Weights 400, 500, 600.
- **Commit Mono** for passwords, codes, keys. Digits, symbols and letters in a revealed password get different colours (`--light`, `--warn`, `--bone`), so `0 O l 1` never confuse.
- Sentence case. Tabular numbers for codes and counts.

## Moon

`drawMoon` paints one-bit pixels on a canvas sized in cells and scaled with `image-rendering: pixelated`. Integer scale only, respecting `devicePixelRatio`.

| Where | Cells x px | Phase |
| --- | --- | --- |
| Lock screen, onboarding | about 150 x 3 | New when locked. Waxes while the password is checked, full when open. Back to new on a wrong password, with one short shake. |
| Rail, also the lock button | 16 x 2 | Time left before auto-lock |
| One-time codes | 11 x 2 | Seconds left, wanes |
| Health | about 84 x 3 | Score |
| Icon, tray, extension button | generated | Tray and extension: full when open, new when locked |

Phase changes are eased, 24 to 30 fps is plenty. With reduced motion, jump to the final phase.

## Obscured secrets

Never bullets. A hidden secret is a strip of dither noise in `--smoke`, one line tall, always the same width so length does not leak. Hover lifts it slightly. Click resolves it left to right into Commit Mono in about 350 ms. It obscures itself again after 30 s, on blur and on lock. Shared component `Obscured`, on canvas.

## Words

As few as possible. An icon with a tooltip beats a label, a label beats a sentence. One line of help only where a mistake would be expensive: master password, recovery key. Say what happened and what to do. Buttons say the action: "Create vault", "Copy", "Update".

## Layout, desktop app

Frameless window, 1080 x 720, min 820 x 560. Title bar 38px: wordmark at left, window buttons at right, all of it draggable.

```
+----+---------------------+------------------------------------+
| V  | Search           +  |   [glyph]                    * ... |
| G  |---------------------|   GitHub                           |
| H  | [g] GitHub          |   github.com                       |
| S  |     jubarte         |                                    |
|    | [n] Netflix         |   Username    jubarte         copy |
|    |     me@mail.com     |   Password    ::::::::::::    copy |
|    |                     |   Code        482 913  (moon) copy |
| () |                     |   Notes       ::::::::::::         |
+----+---------------------+------------------------------------+
  56          304                       rest
```

- Rail: Vault, Generator, Health, Settings. The moon sits at the bottom and locks on click.
- List: glyph, title, username. Favorites first, then by name. A small mark for weak or reused. Search filters as you type.
- Detail: rows with the label in `--ash`. Copy appears on hover and focus. Clicking a value copies it, and the row says "Copied" with a thin bar that drains until the clipboard clears.
- Editing happens in the same place, same rows, not in a dialog.
- Empty vault: the moon at low phase and two actions, "Add login" and "Import".
- Glyphs: monochrome brand marks from `simple-icons` in `--bone` on `--shelf`, about 300 common sites chosen at build time. Otherwise the first letter in Redaction. Never fetched.

## Onboarding

Full window, moon at the side, one thing per step, moon grows with each step.

1. **Welcome.** Wordmark resolving from decay. "Create vault" and a quiet "I have a vault".
2. **Master password.** Two fields, live strength, "Suggest one" gives five words. One line: it cannot be reset.
3. **Authenticator.** QR drawn in our style (still scannable: dark modules on a light plate, quiet zone), the key as text behind a toggle, six boxes that submit themselves.
4. **Recovery key.** Eight groups. Copy, print. One line: with the master password it opens the vault on a new computer or after losing the phone. Then type two groups that the app picks.
5. **Browser.** Three small steps for Chrome with buttons that do them (open extensions page, copy folder path). When the extension appears the pairing code shows right there and "Allow" finishes it. Can be skipped.
6. **Import.** Pick a CSV, see counts, optionally delete the file. Can be skipped.

## Extension

Popup 372 x 520, same tokens. Top: current site and its logins, one click fills. Below: search. Bottom row: generator, lock (moon). Locked: moon and "Unlock". Unpaired: "Connect", then the code.

In the page: a 16px moon at the right end of a login field, a small menu, and a bar in the top right corner that says "Saved" with "Undo", asks "Save login?" or "Update password?", or offers "Use default email" on a signup page. One bar at a time. Everything lives in a closed shadow root. It has to look right on white pages and dark ones.

`Alt+L` (Chrome's shortcut, changed in `chrome://extensions/shortcuts`; Chrome keeps `Ctrl+Shift+L` for itself) does what a click would: on a signup form the default email and a strong password, on a login form the one exact login, otherwise the menu.

## Quality floor

Keyboard for everything: `Ctrl+K` or `/` search, `Ctrl+N` new, `Ctrl+C` copy password, `Ctrl+B` copy username, `Ctrl+L` lock, arrows in the list, `Esc` backs out. Visible focus. Contrast at least 4.5:1 for text. Reduced motion respected. Nothing jumps when data arrives. Every state exists: loading, empty, error, offline, throttled.
