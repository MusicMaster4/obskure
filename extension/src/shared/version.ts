/**
 * Chrome wants 1 to 4 dot separated integers in `version`, so a prerelease
 * like 1.2.3-testing.4 becomes 1.2.3.4 and keeps its full name in
 * `version_name`, which is what the extension reports to the app.
 */

const RELEASE = /^(\d+)\.(\d+)\.(\d+)(?:-testing\.(\d+))?$/;

export interface ManifestVersion {
  version: string;
  versionName: string;
}

export function manifestVersion(pkg: string): ManifestVersion {
  const m = RELEASE.exec(pkg);
  if (!m) throw new Error(`Unsupported version "${pkg}": expected X.Y.Z or X.Y.Z-testing.N`);
  const parts = m.slice(1).filter((p): p is string => p !== undefined);
  for (const p of parts) {
    if (p.length > 1 && p.startsWith("0")) throw new Error(`Unsupported version "${pkg}": leading zero`);
    if (Number(p) > 65535) throw new Error(`Unsupported version "${pkg}": part above 65535`);
  }
  return { version: parts.join("."), versionName: pkg };
}

/** True for anything the app could report as the version on disk. */
export function isReleaseVersion(v: unknown): v is string {
  return typeof v === "string" && v.length <= 40 && RELEASE.test(v);
}
