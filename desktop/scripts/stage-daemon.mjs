import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const desktopDir = path.resolve(__dirname, "..");
const repoRoot = path.resolve(desktopDir, "..");

const exeName = process.platform === "win32" ? "yatd.exe" : "yatd";
const sourceBin = path.join(repoRoot, "cli", "target", "release", exeName);
const destDir = path.join(desktopDir, "resources", "bin");
const destBin = path.join(destDir, exeName);

if (!fs.existsSync(sourceBin)) {
  console.error(
    `Error: Release yatd binary not found at ${sourceBin}.\n` +
      `Run 'just cli-build' (or 'cargo build --release --manifest-path cli/Cargo.toml') first.`,
  );
  process.exit(1);
}

fs.mkdirSync(destDir, { recursive: true });
fs.copyFileSync(sourceBin, destBin);
if (process.platform !== "win32") {
  fs.chmodSync(destBin, 0o755);
}

console.log(`Staged ${sourceBin} -> ${destBin}`);
