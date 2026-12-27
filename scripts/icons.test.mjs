import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { inflateSync } from "node:zlib";

import { ICO_SIZES, OUT, TRAY_SIZES, iconFiles, renderAppIcon, renderTrayIcon } from "./icons.mjs";

const pngSize = (buf) => [buf.readUInt32BE(16), buf.readUInt32BE(20)];
const isPng = (buf) => buf.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));

function icoEntries(buf) {
  expect(buf.readUInt16LE(0)).toBe(0);
  expect(buf.readUInt16LE(2)).toBe(1);
  return Array.from({ length: buf.readUInt16LE(4) }, (_, i) => {
    const at = 6 + 16 * i;
    const size = buf[at] || 256;
    const body = buf.subarray(buf.readUInt32LE(at + 12), buf.readUInt32LE(at + 12) + buf.readUInt32LE(at + 8));
    return { size, body };
  });
}

/** A PNG with its pixel data unpacked: zlib builds compress the same pixels differently. */
function unpacked(png) {
  const chunks = [];
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
    const type = png.toString("latin1", at + 4, at + 8);
    const data = png.subarray(at + 8, at + 8 + png.readUInt32BE(at));
    chunks.push([type, (type === "IDAT" ? inflateSync(data) : data).toString("base64")]);
  }
  return chunks;
}

const content = (name, buf) =>
  name.endsWith(".ico")
    ? icoEntries(buf).map(({ size, body }) => [size, isPng(body) ? unpacked(body) : body.toString("base64")])
    : unpacked(buf);

describe("app icon", () => {
  test("icon.ico holds every size, each drawn on its own grid", () => {
    const entries = icoEntries(iconFiles()["icon.ico"]);
    expect(entries.map((e) => e.size)).toEqual(ICO_SIZES);
    for (const required of [16, 24, 32, 48, 256]) expect(ICO_SIZES).toContain(required);
    for (const { size, body } of entries) {
      if (size === 256) {
        expect(isPng(body)).toBe(true);
        expect(pngSize(body)).toEqual([256, 256]);
      } else {
        expect(body.readUInt32LE(0)).toBe(40);
        expect(body.readInt32LE(4)).toBe(size);
        expect(body.readInt32LE(8)).toBe(size * 2);
      }
    }
  });

  test("every size has opaque moon pixels in the light colour and transparent corners", () => {
    for (const size of ICO_SIZES) {
      const img = renderAppIcon(size);
      expect(img.data[3]).toBe(0);
      let light = 0;
      for (let i = 0; i < img.data.length; i += 4) if (img.data[i] === 0xf2 && img.data[i + 1] === 0xdf && img.data[i + 2] === 0xb3) light += 1;
      expect(light).toBeGreaterThan(size * size * 0.12);
    }
  });

  test("the PNGs listed in tauri.conf.json have the sizes their names say", () => {
    const files = iconFiles();
    expect(pngSize(files["32x32.png"])).toEqual([32, 32]);
    expect(pngSize(files["128x128.png"])).toEqual([128, 128]);
    expect(pngSize(files["128x128@2x.png"])).toEqual([256, 256]);
    const config = JSON.parse(readFileSync(path.join(OUT, "..", "tauri.conf.json"), "utf8"));
    for (const icon of config.bundle.icon) expect(Object.keys(files)).toContain(path.basename(icon));
  });
});

describe("tray icons", () => {
  test("locked and unlocked differ at every size", () => {
    for (const size of TRAY_SIZES) {
      const open = renderTrayIcon(size, "unlocked");
      const closed = renderTrayIcon(size, "locked");
      expect(open.width).toBe(size);
      expect(Buffer.from(open.data).equals(Buffer.from(closed.data))).toBe(false);
    }
  });

  test("unknown sizes and states are refused", () => {
    expect(() => renderTrayIcon(18, "locked")).toThrow();
    expect(() => renderTrayIcon(16, "asleep")).toThrow();
  });
});

describe("generated files", () => {
  test("the icons on disk are what scripts/icons.mjs draws from moon.ts (run it after changing the moon)", () => {
    for (const [name, bytes] of Object.entries(iconFiles())) {
      const file = path.join(OUT, name);
      expect(existsSync(file)).toBe(true);
      expect(Bun.deepEquals(content(name, readFileSync(file)), content(name, bytes))).toBe(true);
    }
  });
});
