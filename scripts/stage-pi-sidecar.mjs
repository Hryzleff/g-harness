/**
 * Downloads and stages the official standalone `pi` runtime into
 * `src-tauri/resources/pi/` so Tauri bundles it inside the installer.
 *
 * Usage:
 *   node scripts/stage-pi-sidecar.mjs [--target <rust-triple>] [--clean]
 *
 * Supported targets:
 *   - x86_64-pc-windows-msvc / x86_64-pc-windows-gnu -> pi-windows-x64.zip
 *   - aarch64-apple-darwin                           -> pi-darwin-arm64.tar.gz
 *   - x86_64-apple-darwin                            -> pi-darwin-x64.tar.gz
 *   - x86_64-unknown-linux-gnu                       -> pi-linux-x64.tar.gz
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const PI_VERSION = "1.8.0";
const RELEASE_BASE = `https://github.com/earendil-works/pi/releases/download/v${PI_VERSION}`;

const TARGETS = {
  "x86_64-pc-windows-msvc": {
    asset: "pi-windows-x64.zip",
    sha256: "0281e77aa0f6f0c7d7dbdc06dd1506595641fc33668bade8ab5e319d686ed879",
    binary: "pi.exe",
    archive: "zip",
  },
  "x86_64-pc-windows-gnu": {
    asset: "pi-windows-x64.zip",
    sha256: "0281e77aa0f6f0c7d7dbdc06dd1506595641fc33668bade8ab5e319d686ed879",
    binary: "pi.exe",
    archive: "zip",
  },
  "aarch64-apple-darwin": {
    asset: "pi-darwin-arm64.tar.gz",
    sha256: "d5e34f47eea56ec0aad6ef1a3bebb7256dc33392cae5b642f51a35a8443604c4",
    binary: "pi",
    archive: "tar.gz",
  },
  "x86_64-apple-darwin": {
    asset: "pi-darwin-x64.tar.gz",
    sha256: "54f3bfabcac202c0787aa80e5948798e4d35afeed8e492dab8e11e1cad21eccb",
    binary: "pi",
    archive: "tar.gz",
  },
  "x86_64-unknown-linux-gnu": {
    asset: "pi-linux-x64.tar.gz",
    sha256: "acb943e33e71fe6f4db786f869724d3f43fa20dccac5d6b6b7e0d7461831a2f0",
    binary: "pi",
    archive: "tar.gz",
  },
};

// Keep only what the standalone runtime needs at execution time; skip docs,
// examples, export-html, and changelog to keep installers lean.
const RUNTIME_ENTRIES = ["package.json", "photon_rs_bg.wasm", "native", "theme"];

const ROOT = resolve(import.meta.dirname, "..");
const DEST = join(ROOT, "src-tauri", "resources", "pi");
const MANIFEST = join(DEST, ".staged-manifest.json");

function hostTarget() {
  if (process.platform === "win32" && process.arch === "x64") return "x86_64-pc-windows-msvc";
  if (process.platform === "darwin" && process.arch === "arm64") return "aarch64-apple-darwin";
  if (process.platform === "darwin" && process.arch === "x64") return "x86_64-apple-darwin";
  if (process.platform === "linux" && process.arch === "x64") return "x86_64-unknown-linux-gnu";
  throw new Error(`Unsupported host platform: ${process.platform}/${process.arch}`);
}

function parseArgs(argv) {
  let target = "";
  let clean = false;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--clean") {
      clean = true;
    } else if (arg === "--target" && argv[i + 1]) {
      target = argv[++i].trim();
    } else if (arg.startsWith("--target=")) {
      target = arg.slice("--target=".length).trim();
    }
  }
  return { target: target || hostTarget(), clean };
}

function cleanDest() {
  mkdirSync(DEST, { recursive: true });
  for (const entry of readdirSync(DEST)) {
    if (entry === ".gitkeep") continue;
    rmSync(join(DEST, entry), { recursive: true, force: true });
  }
}

function sha256File(path) {
  const hash = createHash("sha256");
  hash.update(readFileSync(path));
  return hash.digest("hex");
}

function run(command, args, label) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) {
    throw new Error(`${label} failed to spawn ${command}: ${result.error.message}`);
  }
  if (result.status !== 0) {
    throw new Error(`${label} exited with code ${result.status}`);
  }
}

function findExtractedRoot(extractDir, binaryName) {
  if (existsSync(join(extractDir, binaryName))) return extractDir;
  const nested = join(extractDir, "pi");
  if (existsSync(join(nested, binaryName))) return nested;
  throw new Error(`Could not find ${binaryName} inside extracted archive`);
}

function isHostCompatible(target) {
  if (process.platform === "win32") return target.includes("windows") && process.arch === "x64";
  if (process.platform === "darwin") {
    return (
      (process.arch === "arm64" && target === "aarch64-apple-darwin") ||
      (process.arch === "x64" && target === "x86_64-apple-darwin")
    );
  }
  if (process.platform === "linux") return target === "x86_64-unknown-linux-gnu" && process.arch === "x64";
  return false;
}

const { target, clean } = parseArgs(process.argv.slice(2));
if (clean) {
  cleanDest();
  console.log(`Cleaned ${DEST}`);
  process.exit(0);
}

const spec = TARGETS[target];
if (!spec) {
  throw new Error(
    `Unknown target "${target}". Supported: ${Object.keys(TARGETS).join(", ")}`,
  );
}

if (existsSync(MANIFEST) && existsSync(join(DEST, spec.binary))) {
  try {
    const existing = JSON.parse(readFileSync(MANIFEST, "utf8"));
    if (
      existing.version === PI_VERSION &&
      existing.asset === spec.asset &&
      existing.sha256 === spec.sha256
    ) {
      console.log(`Sidecar pi v${PI_VERSION} (${spec.asset}) already staged in ${DEST}`);
      process.exit(0);
    }
  } catch {
    // Re-stage when manifest is unreadable.
  }
}

const work = mkdtempSync(join(tmpdir(), "gh-stage-pi-"));
try {
  const archivePath = join(work, spec.asset);
  const extractDir = join(work, "extracted");
  mkdirSync(extractDir, { recursive: true });

  const url = `${RELEASE_BASE}/${spec.asset}`;
  console.log(`Downloading ${url}...`);
  const curl = process.platform === "win32" ? "curl.exe" : "curl";
  run(curl, ["-fsSL", "--retry", "3", "-o", archivePath, url], "download");

  const actualSha = sha256File(archivePath);
  if (actualSha !== spec.sha256) {
    throw new Error(
      `SHA256 mismatch for ${spec.asset}: expected ${spec.sha256}, got ${actualSha}`,
    );
  }
  console.log(`SHA256 verified: ${actualSha}`);

  if (spec.archive === "zip") {
    if (process.platform === "win32") {
      run(
        "powershell.exe",
        [
          "-NoProfile",
          "-NonInteractive",
          "-Command",
          `Expand-Archive -LiteralPath '${archivePath.replace(/'/g, "''")}' -DestinationPath '${extractDir.replace(/'/g, "''")}' -Force`,
        ],
        "extract zip",
      );
    } else {
      run("unzip", ["-q", archivePath, "-d", extractDir], "extract zip");
    }
  } else {
    run("tar", ["-xzf", archivePath, "-C", extractDir], "extract tar.gz");
  }

  const root = findExtractedRoot(extractDir, spec.binary);
  cleanDest();

  const entriesToCopy = [spec.binary, ...RUNTIME_ENTRIES];
  for (const name of entriesToCopy) {
    const src = join(root, name);
    if (!existsSync(src)) {
      if (name === spec.binary || name === "package.json") {
        throw new Error(`Required runtime entry missing from archive: ${name}`);
      }
      continue;
    }
    cpSync(src, join(DEST, name), { recursive: true });
  }

  const destBinary = join(DEST, spec.binary);
  if (process.platform !== "win32") {
    chmodSync(destBinary, 0o755);
  }

  if (isHostCompatible(target)) {
    const probe = spawnSync(destBinary, ["--version"], { encoding: "utf8" });
    if (probe.status !== 0) {
      throw new Error(`Staged binary failed --version: ${probe.stderr || probe.stdout}`);
    }
    console.log(`Staged binary probe: ${probe.stdout.trim()}`);
  }

  writeFileSync(
    MANIFEST,
    JSON.stringify(
      { version: PI_VERSION, target, asset: spec.asset, sha256: spec.sha256 },
      null,
      2,
    ) + "\n",
  );

  const binarySize = statSync(destBinary).size;
  console.log(
    `Staged pi v${PI_VERSION} (${spec.asset}, ${(binarySize / 1024 / 1024).toFixed(1)} MiB) into ${DEST}`,
  );
} finally {
  rmSync(work, { recursive: true, force: true });
}
