import fs from "node:fs";
import path from "node:path";

/** Resolves a bundled desktop asset from `<appRoot>/assets` or `<resourcesPath>/assets`. */
export function resolveAssetPath(
  appRoot: string,
  filename: string,
  resourcesPath: string | undefined = process.resourcesPath,
): string | null {
  const candidates = [
    path.resolve(appRoot, "assets", filename),
    resourcesPath ? path.join(resourcesPath, "assets", filename) : null,
  ].filter((p): p is string => Boolean(p));

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  return null;
}
