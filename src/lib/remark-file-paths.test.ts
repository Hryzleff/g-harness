import type { Link, Root, RootContent } from "mdast";
import remarkParse from "remark-parse";
import { unified } from "unified";
import { describe, expect, it } from "vitest";
import { fileLinkTarget, remarkFilePaths } from "./remark-file-paths";

function parse(markdown: string): Root {
  const processor = unified().use(remarkParse).use(remarkFilePaths);
  return processor.runSync(processor.parse(markdown)) as Root;
}

function links(node: RootContent | Root): Link[] {
  const found: Link[] = [];
  if (node.type === "link" && node.url.startsWith("gh-file:")) found.push(node);
  if ("children" in node) {
    for (const child of node.children as RootContent[]) found.push(...links(child));
  }
  return found;
}

describe("remarkFilePaths", () => {
  it("wraps path:line in a gh-file link and keeps the visible text", () => {
    const tree = parse("Look at src-tauri/src/lib.rs:42 now.");
    const found = links(tree);
    expect(found).toHaveLength(1);
    expect(found[0].url).toBe("gh-file:src-tauri/src/lib.rs:42");
    expect(found[0].children).toEqual([{ type: "text", value: "src-tauri/src/lib.rs:42" }]);
  });

  it("wraps a path without a line number", () => {
    const found = links(parse("See src/lib/api.ts."));
    expect(found).toHaveLength(1);
    expect(found[0].url).toBe("gh-file:src/lib/api.ts");
  });

  it("leaves inline code, fenced code and existing links alone", () => {
    expect(links(parse("`src-tauri/src/lib.rs:42`"))).toHaveLength(0);
    expect(links(parse("```\nsrc-tauri/src/lib.rs:42\n```"))).toHaveLength(0);
    expect(links(parse("[lib](https://example.com/a/b.ts)"))).toHaveLength(0);
  });

  it("does not wrap URLs", () => {
    expect(links(parse("https://example.com/path/to/file.ts"))).toHaveLength(0);
  });

  it("does not wrap bare words without a slash or a known extension", () => {
    expect(links(parse("README.md"))).toHaveLength(0);
    expect(links(parse("src/main"))).toHaveLength(0);
  });

  it("keeps surrounding text intact", () => {
    const paragraph = parse("a src/lib/api.ts b").children[0];
    expect(paragraph.type).toBe("paragraph");
    if (paragraph.type !== "paragraph") throw new Error("expected a paragraph");
    expect(paragraph.children.map((child) => child.type)).toEqual(["text", "link", "text"]);
    expect(paragraph.children[0]).toEqual({ type: "text", value: "a " });
    expect(paragraph.children[2]).toEqual({ type: "text", value: " b" });
  });
});

describe("fileLinkTarget", () => {
  it("splits a gh-file url back into path and line", () => {
    expect(fileLinkTarget("gh-file:src-tauri/src/lib.rs:42")).toEqual({
      path: "src-tauri/src/lib.rs",
      line: 42,
    });
    expect(fileLinkTarget("gh-file:src/lib/api.ts")).toEqual({
      path: "src/lib/api.ts",
      line: null,
    });
  });

  it("ignores other urls", () => {
    expect(fileLinkTarget("https://example.com/a.ts")).toBeNull();
    expect(fileLinkTarget(undefined)).toBeNull();
  });
});
