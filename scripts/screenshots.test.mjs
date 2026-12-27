import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { OUT, SHOTS, main, pickShots } from "./screenshots.mjs";

const ROOT = resolve(import.meta.dir, "..");

function readmeImages() {
  const text = readFileSync(join(ROOT, "README.md"), "utf8");
  return [...text.matchAll(/docs\/images\/([\w.-]+\.png)/g)].map((m) => m[1]);
}

describe("screenshots", () => {
  test("every image the README shows is one the script makes, and it exists", () => {
    const made = new Set(SHOTS.map((s) => `${s.name}.png`));
    const shown = readmeImages();
    expect(shown.length).toBeGreaterThan(0);
    for (const name of shown) {
      expect(made.has(name)).toBe(true);
      expect(existsSync(join(OUT, name))).toBe(true);
    }
  });

  test("every shot has a unique name and a known server", () => {
    expect(new Set(SHOTS.map((s) => s.name)).size).toBe(SHOTS.length);
    for (const s of SHOTS) expect(["app", "popup", "page"]).toContain(s.server);
  });

  test("a subset can be picked by name, unknown names are refused", () => {
    expect(pickShots([]).length).toBe(SHOTS.length);
    expect(pickShots(["banner"]).map((s) => s.name)).toEqual(["banner"]);
    expect(() => pickShots(["banner", "nope"])).toThrow("nope");
  });

  test("refuses to run inside Bun, where the pages would never load", async () => {
    await expect(main(["banner"])).rejects.toThrow("node");
  });
});
