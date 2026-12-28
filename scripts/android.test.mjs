import { expect, test } from "bun:test";
import { androidVersion } from "./android.mjs";

test("Android updates stay in their own channel and advance numerically", () => {
  const beta = androidVersion("1.0.1-testing.9");
  const stable = androidVersion("1.0.1");
  expect(beta.id).not.toBe(stable.id);
  expect(beta.route).toBe("download/channel-testing");
  expect(beta.asset).toBe("obskure-testing.apk");
  expect(stable.route).toBe("latest/download");
  expect(stable.asset).toBe("obskure.apk");
  expect(androidVersion("1.0.1-testing.10").code).toBeGreaterThan(beta.code);
  expect(androidVersion("1.0.2-testing.1").code).toBeGreaterThan(androidVersion("1.0.1-testing.999").code);
  expect(androidVersion("2.0.0").code).toBeGreaterThan(androidVersion("1.99.99").code);
  for (const invalid of ["other", "v1.0.1", "1.0.100", "1.0.0-testing.1000", "1.0.1\n"]) {
    expect(() => androidVersion(invalid)).toThrow();
  }
});
