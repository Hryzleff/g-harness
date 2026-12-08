import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Scoped typography gate for Task 12. Task 15 broadens the scan to all of
 * `src/**\/*.{ts,tsx,css}`; until then only the shared primitives and the
 * global stylesheet are checked.
 */
const ROOT = fileURLToPath(new URL("../..", import.meta.url));
const SCAN_DIRS = ["src/components/ui", "src/components/reui"];
const SCAN_FILES = ["src/index.css"];

type Finding = {
  file: string;
  line: number;
  source: string;
  reason: string;
};

function collectFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const fullPath = join(directory, entry.name);
    if (entry.isDirectory()) return collectFiles(fullPath);
    return entry.isFile() ? [fullPath] : [];
  });
}

function scanFile(file: string): Finding[] {
  const relPath = relative(ROOT, file).replace(/\\/g, "/");
  const findings: Finding[] = [];
  const lines = readFileSync(file, "utf8").split(/\r?\n/);

  lines.forEach((source, index) => {
    const line = index + 1;

    for (const match of source.matchAll(/text-\[([0-9.]+)px\]/g)) {
      findings.push({
        file: relPath,
        line,
        source: match[0],
        reason: "pixel font-size class",
      });
    }

    for (const match of source.matchAll(/text-\[([0-9.]+)rem\]/g)) {
      if (Number(match[1]) < 0.75) {
        findings.push({
          file: relPath,
          line,
          source: match[0],
          reason: "font-size below 0.75rem",
        });
      }
    }

    if (relPath.endsWith(".css")) {
      for (const match of source.matchAll(/font-size:\s*([0-9.]+)px/g)) {
        findings.push({
          file: relPath,
          line,
          source: match[0],
          reason: "pixel CSS font-size",
        });
      }
    }
  });

  return findings;
}

describe("typography scale", () => {
  it("keeps UI primitives on rem sizes of at least 0.75rem", () => {
    const files = [
      ...SCAN_DIRS.flatMap((directory) => collectFiles(join(ROOT, directory))),
      ...SCAN_FILES.map((file) => join(ROOT, file)),
    ];

    const findings = files
      .flatMap(scanFile)
      .map((finding) => `${finding.file}:${finding.line} [${finding.reason}] ${finding.source}`);

    expect(findings, `\n${findings.join("\n")}\n`).toEqual([]);
  });
});
