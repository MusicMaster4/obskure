// contact sheet: node sheet.mjs out.png cols width files...
import { chromium } from "playwright"; import { readFileSync } from "node:fs";
const [,, out, cols, w, ...files] = process.argv;
const html = `<body style="margin:0;background:#555;display:grid;grid-template-columns:repeat(${cols},${w}px);gap:8px;padding:8px;width:max-content">${files.map(f=>`<img style="width:${w}px;display:block" src="data:image/png;base64,${readFileSync(f).toString("base64")}">`).join("")}</body>`;
const b = await chromium.launch(); const p = await b.newPage({ viewport: { width: cols*(+w+8)+8, height: 800 } });
await p.setContent(html); await p.waitForTimeout(200); await p.screenshot({ path: out, fullPage: true }); await b.close();
