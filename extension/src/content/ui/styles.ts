/**
 * Styles for the in-page UI, inside the closed shadow root. Values come from
 * tokens.css, which host.ts adopts for :host. Fonts fall back to the system
 * ones in the tokens: nothing is loaded into the page.
 *
 * No opacity, transform or filter on the menu and bar, ever: the visibility
 * check that guards their clicks treats any of them as hidden.
 */
export const CSS = /* css */ `
:host {
  --ob-shadow: 0 4px 0 0 color-mix(in oklab, var(--night), black 55%);
  font: 400 13px/1.4 var(--sans);
  color: var(--bone);
}
* { box-sizing: border-box; }
button { font: inherit; color: inherit; background: none; border: 0; margin: 0; padding: 0; cursor: pointer; }
canvas { display: block; image-rendering: pixelated; flex: none; }
/* Every word we show, as generated content: see setText in art.ts. */
[data-t]::before { content: attr(data-t); }

.layer { position: fixed; inset: 0 auto auto 0; width: 0; height: 0; overflow: visible; }

.moon {
  position: fixed;
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  margin: 0;
  border-radius: 50%;
  pointer-events: auto;
  cursor: pointer;
}
.moon[hidden] { display: none; }
.moon:hover canvas { outline: 1px solid var(--line-strong); outline-offset: 1px; border-radius: 50%; }

.menu, .bar {
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 0;
  overflow: hidden;
  pointer-events: auto;
  color: var(--bone);
  background: var(--chamber);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  box-shadow: var(--ob-shadow);
  font: 400 13px/1.4 var(--sans);
  text-align: left;
  user-select: none;
  color-scheme: dark;
}
.menu:not(:popover-open), .bar:not(:popover-open) { display: none; }

.menu { width: 296px; height: 218px; display: flex; flex-direction: column; }
.menu.short { height: 134px; }
.menu.offer { height: 58px; }
.menu.offer .body { padding: 5px; overflow: hidden; }
.body.addresses .row { height: 42px; }

.head {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 38px;
  padding: 0 12px;
  flex: none;
  border-bottom: 1px solid var(--line);
}
.site { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--ash); font-size: var(--t-xs); letter-spacing: 0.01em; }

.body { flex: 1; min-height: 0; overflow-y: auto; padding: 4px; scrollbar-width: thin; scrollbar-color: var(--lift) transparent; }

.row {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  height: 46px;
  padding: 0 8px;
  border-radius: 8px;
  outline: none;
}
.row:hover, .row.on { background: var(--shelf); }
.row:focus-visible { outline: 2px solid var(--light); outline-offset: -2px; }
.glyph {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  flex: none;
  border-radius: 8px;
  background: var(--shelf);
  color: var(--bone);
  font: 400 16px/1 var(--display);
}
.row:hover .glyph, .row.on .glyph { background: var(--lift); }
.glyph.key { color: var(--light); }
.glyph svg { width: 16px; height: 16px; }
.text { display: flex; flex-direction: column; min-width: 0; flex: 1; }
.title, .sub { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.title { font-weight: 500; color: var(--bone); }
.sub { font-size: var(--t-xs); color: var(--ash); }
.tag { flex: none; font-size: 10.5px; font-weight: 600; letter-spacing: 0.04em; color: var(--ash); padding: 2px 6px; border-radius: 5px; background: var(--shelf); }

.note {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  height: 100%;
  padding: 8px 18px 10px;
  text-align: center;
}
.note p { margin: 0; color: var(--ash); font-size: var(--t-sm); max-width: 230px; }
.note strong { display: block; color: var(--bone); font-weight: 600; font-size: var(--t-sm); margin-bottom: 2px; }

.foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  height: 38px;
  flex: none;
  padding: 0 6px;
  border-top: 1px solid var(--line);
}
.foot:empty { display: none; }

.btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 30px;
  padding: 0 12px;
  border-radius: 8px;
  font-size: var(--t-xs);
  font-weight: 600;
  white-space: nowrap;
}
.btn:focus-visible { outline: 2px solid var(--light); outline-offset: 2px; }
.btn.primary { background: var(--light); color: var(--on-light); }
.btn.primary:hover { background: color-mix(in oklab, var(--light), white 14%); }
.btn.primary:active { background: var(--light-press); }
.btn.quiet { color: var(--ash); }
.btn.quiet:hover { color: var(--bone); background: var(--shelf); }
.btn.icon { width: 30px; padding: 0; color: var(--ash); }
.btn.icon:hover { color: var(--bone); background: var(--shelf); }
.btn.icon svg { width: 16px; height: 16px; }

.skeleton { height: 46px; margin: 0; padding: 0 8px; display: flex; align-items: center; gap: 10px; }
.skeleton i { display: block; height: 8px; border-radius: 4px; background: var(--shelf); }
.skeleton .g { width: 28px; height: 28px; border-radius: 8px; }

.bar { width: 372px; height: 64px; display: flex; align-items: center; gap: 12px; padding: 0 12px 0 14px; }
.bar .text { gap: 1px; }
.bar .title { font-weight: 600; }
.bar .actions { display: flex; gap: 4px; flex: none; }
.bar .error { color: var(--bad); }
.keys { display: flex; gap: 3px; margin-top: 4px; }
kbd { font: 400 10.5px/1 var(--mono); min-width: 18px; padding: 3px 5px; border-radius: 4px; background: var(--shelf); color: var(--ash); text-align: center; }

@media (prefers-reduced-motion: no-preference) {
  .row, .btn { transition: background-color var(--fast) var(--ease), color var(--fast) var(--ease); }
}
`;
