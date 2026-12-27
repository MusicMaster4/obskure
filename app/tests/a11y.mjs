// Contrast and focus checks that run inside the page.

/** Visible text below 4.5:1 (3:1 for large text) against what is really behind it. */
export async function checkContrast(page) {
  return page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    const rgba = (color) => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = "#000";
      ctx.fillStyle = color;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return [r, g, b, a / 255];
    };
    const over = (top, bottom) => {
      const a = top[3];
      return [0, 1, 2].map((i) => top[i] * a + bottom[i] * (1 - a)).concat(1);
    };
    const lum = ([r, g, b]) => {
      const c = [r, g, b].map((v) => {
        v /= 255;
        return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    };
    const background = (el) => {
      const layers = [];
      for (let e = el; e; e = e.parentElement) {
        const c = rgba(getComputedStyle(e).backgroundColor);
        if (c[3] > 0) layers.push(c);
        if (c[3] >= 1) break;
      }
      let bg = rgba(getComputedStyle(document.body).backgroundColor);
      for (const layer of layers.reverse()) bg = over(layer, bg);
      return bg;
    };
    const opacity = (el) => {
      let o = 1;
      for (let e = el; e; e = e.parentElement) o *= Number(getComputedStyle(e).opacity);
      return o;
    };
    const problems = [];
    const seen = new Set();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const text = node.textContent.trim();
      const el = node.parentElement;
      if (!text || !el || seen.has(el)) continue;
      seen.add(el);
      if (el.closest(":disabled, [aria-disabled='true'], [aria-hidden='true'], .sr-only, option")) continue;
      const style = getComputedStyle(el);
      const box = el.getBoundingClientRect();
      if (style.visibility !== "visible" || box.width === 0 || box.height === 0) continue;
      if (box.bottom < 0 || box.top > innerHeight || box.right < 0 || box.left > innerWidth) continue;
      const o = opacity(el);
      if (o < 0.05) continue;
      const bg = background(el);
      const fgRaw = rgba(style.color);
      const fg = over([fgRaw[0], fgRaw[1], fgRaw[2], fgRaw[3] * o], bg);
      const l1 = lum(fg);
      const l2 = lum(bg);
      const ratio = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
      const size = parseFloat(style.fontSize);
      const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
      if (ratio < (large ? 3 : 4.5)) problems.push(`"${text.slice(0, 40)}" ${ratio.toFixed(2)}:1`);
    }
    return problems;
  });
}

/** Tabs through the page and reports controls that take focus without showing it. */
export async function checkFocus(page, tabs) {
  const problems = [];
  const visited = new Set();
  await page.addStyleTag({ content: "*, *::before, *::after { transition: none !important; animation: none !important; }" });
  await page.mouse.click(2, 300);
  for (let i = 0; i < tabs; i += 1) {
    await page.keyboard.press("Tab");
    const r = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      const name = `${el.tagName.toLowerCase()}${el.getAttribute("aria-label") ? ` "${el.getAttribute("aria-label")}"` : el.textContent.trim() ? ` "${el.textContent.trim().slice(0, 30)}"` : ""}`;
      const s = getComputedStyle(el);
      const outline = s.outlineStyle !== "none" && parseFloat(s.outlineWidth) >= 1.5;
      const light = getComputedStyle(document.documentElement).getPropertyValue("--light").trim();
      const probe = document.createElement("span");
      probe.style.color = light;
      document.body.append(probe);
      const lightRgb = getComputedStyle(probe).color;
      probe.remove();
      const ring = (node) => node && getComputedStyle(node).borderTopColor === lightRgb && parseFloat(getComputedStyle(node).borderTopWidth) >= 1;
      const boxed = ring(el.closest(".ob-field-box, .search")) || ring(el) || (el.classList.contains("ob-code-input") && !!el.parentElement?.querySelector(".ob-code-box.ob-active"));
      return { name, key: name + el.outerHTML.length, ok: outline || boxed };
    });
    if (!r) continue;
    if (visited.has(r.key)) break;
    visited.add(r.key);
    if (!r.ok) problems.push(r.name);
  }
  return problems;
}
