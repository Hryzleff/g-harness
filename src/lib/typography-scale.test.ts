import { readFileSync, readdirSync } from "node:fs";
import { extname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Anti-regression gate for the UI scale (spec §7). Every source file under
 * `src` must stay on the rem typography scale and must not reference the
 * external pi agent directory. The gate scans itself for the forbidden
 * patterns, so the test file is the only skipped file.
 */
const ROOT = fileURLToPath(new URL("../..", import.meta.url));
const SRC_DIR = join(ROOT, "src");
const SELF = fileURLToPath(import.meta.url);
const SCAN_EXTENSIONS = new Set([".ts", ".tsx", ".css"]);

type Finding = {
  file: string;
  line: number;
  source: string;
  reason: string;
};

function collectFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const fullPath = join(directory, entry.name);
    if (entry.isDirectory()) {
      return entry.name === "node_modules" ? [] : collectFiles(fullPath);
    }
    if (!entry.isFile() || !SCAN_EXTENSIONS.has(extname(entry.name))) return [];
    return [fullPath];
  });
}

function scanFiles(): string[] {
  const allFiles = collectFiles(SRC_DIR);
  expect(allFiles.length, "walker found no files under src").toBeGreaterThan(0);

  for (const extension of SCAN_EXTENSIONS) {
    expect(
      allFiles.some((file) => extname(file) === extension),
      `walker found no ${extension} files under src`,
    ).toBe(true);
  }

  const files = allFiles.filter((file) => relative(file, SELF) !== "");
  expect(
    files.length,
    "walker found no files under src after skipping the gate itself",
  ).toBeGreaterThan(0);
  return files;
}

function readLines(file: string): { relPath: string; lines: string[] } {
  return {
    relPath: relative(ROOT, file).replace(/\\/g, "/"),
    lines: readFileSync(file, "utf8").split(/\r?\n/),
  };
}

function typographyFindings(file: string): Finding[] {
  const { relPath, lines } = readLines(file);
  const findings: Finding[] = [];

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

function externalPiPathFindings(file: string): Finding[] {
  const { relPath, lines } = readLines(file);
  const findings: Finding[] = [];

  lines.forEach((source, index) => {
    for (const match of source.matchAll(/~[\\/]\.pi|\.pi[\\/]/g)) {
      findings.push({
        file: relPath,
        line: index + 1,
        source: match[0],
        reason: "external pi path reference",
      });
    }
  });

  return findings;
}

function report(findings: Finding[]): string[] {
  return findings.map(
    (finding) => `${finding.file}:${finding.line} [${finding.reason}] ${finding.source}`,
  );
}

describe("ui typography and isolation", () => {
  it("keeps all UI source on rem sizes of at least 0.75rem", () => {
    const messages = report(scanFiles().flatMap(typographyFindings));
    expect(messages, `\n${messages.join("\n")}\n`).toEqual([]);
  });

  it("does not reference external pi paths in UI source", () => {
    const messages = report(scanFiles().flatMap(externalPiPathFindings));
    expect(messages, `\n${messages.join("\n")}\n`).toEqual([]);
  });
});
