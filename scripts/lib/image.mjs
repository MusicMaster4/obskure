/**
 * Just enough image code for the generated icons: an RGBA canvas, a PNG
 * encoder and an ICO writer (BMP entries below 256 px, PNG at 256 px, which
 * is what every Windows tool reads).
 */
import { deflateSync } from "node:zlib";

import { crc32 } from "./zip.mjs";

export function canvas(width, height) {
  return { width, height, data: new Uint8Array(width * height * 4) };
}

export function hex(color, alpha = 255) {
  const m = /^#([0-9a-f]{6})$/i.exec(color);
  if (!m) throw new Error(`not a #rrggbb colour: ${color}`);
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255, alpha];
}

/** Paints `rgba` over the pixel with straight alpha blending. */
export function blend(img, x, y, rgba) {
  if (x < 0 || y < 0 || x >= img.width || y >= img.height) return;
  const i = (y * img.width + x) * 4;
  const a = rgba[3] / 255;
  const under = img.data[i + 3] / 255;
  const out = a + under * (1 - a);
  if (out === 0) return;
  for (let c = 0; c < 3; c += 1) img.data[i + c] = Math.round((rgba[c] * a + img.data[i + c] * under * (1 - a)) / out);
  img.data[i + 3] = Math.round(out * 255);
}

export function fill(img, x, y, w, h, rgba) {
  for (let j = y; j < y + h; j += 1) for (let i = x; i < x + w; i += 1) blend(img, i, j, rgba);
}

function chunk(type, body) {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(body.length, 0);
  head.write(type, 4, "latin1");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), body])), 0);
  return Buffer.concat([head, body, crc]);
}

export function png(img) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(img.width, 0);
  header.writeUInt32BE(img.height, 4);
  header[8] = 8; // bit depth
  header[9] = 6; // RGBA
  const stride = img.width * 4;
  const raw = Buffer.alloc((stride + 1) * img.height);
  for (let y = 0; y < img.height; y += 1) {
    raw[y * (stride + 1)] = 0;
    Buffer.from(img.data.buffer, img.data.byteOffset + y * stride, stride).copy(raw, y * (stride + 1) + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** 32-bit BGRA DIB, bottom-up, with the AND mask Windows still expects. */
function dib(img) {
  const { width, height } = img;
  const maskStride = Math.ceil(width / 32) * 4;
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(width, 4);
  header.writeInt32LE(height * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  const pixels = Buffer.alloc(width * height * 4);
  const mask = Buffer.alloc(maskStride * height);
  for (let y = 0; y < height; y += 1) {
    const row = height - 1 - y;
    for (let x = 0; x < width; x += 1) {
      const s = (y * width + x) * 4;
      const d = (row * width + x) * 4;
      pixels[d] = img.data[s + 2];
      pixels[d + 1] = img.data[s + 1];
      pixels[d + 2] = img.data[s];
      pixels[d + 3] = img.data[s + 3];
      if (img.data[s + 3] === 0) mask[row * maskStride + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return Buffer.concat([header, pixels, mask]);
}

export function ico(images) {
  const sorted = [...images].sort((a, b) => a.width - b.width);
  const bodies = sorted.map((img) => (img.width >= 256 ? png(img) : dib(img)));
  const head = Buffer.alloc(6 + 16 * sorted.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(sorted.length, 4);
  let offset = head.length;
  sorted.forEach((img, i) => {
    const at = 6 + 16 * i;
    if (img.width !== img.height || img.width > 256) throw new Error("icon images must be square and at most 256 px");
    head[at] = img.width === 256 ? 0 : img.width;
    head[at + 1] = img.height === 256 ? 0 : img.height;
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(bodies[i].length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += bodies[i].length;
  });
  return Buffer.concat([head, ...bodies]);
}

/** Nearest neighbour enlargement, for looking at small icons. */
export function enlarge(img, factor) {
  const out = canvas(img.width * factor, img.height * factor);
  for (let y = 0; y < out.height; y += 1) {
    for (let x = 0; x < out.width; x += 1) {
      const s = (Math.floor(y / factor) * img.width + Math.floor(x / factor)) * 4;
      out.data.set(img.data.subarray(s, s + 4), (y * out.width + x) * 4);
    }
  }
  return out;
}
