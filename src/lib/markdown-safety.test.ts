import { describe, expect, it } from "vitest";
import {
  HTML_PREVIEW_CSP,
  HTML_PREVIEW_SANDBOX,
  htmlSrcDoc,
  isFenceClosed,
  sanitizeLink,
  sanitizeSchema,
} from "./markdown-safety";

describe("sanitizeLink", () => {
  it("drops javascript: and other executable schemes", () => {
    expect(sanitizeLink("javascript:alert(1)")).toBeUndefined();
    expect(sanitizeLink("JavaScript:alert(1)")).toBeUndefined();
    expect(sanitizeLink("data:text/html,<script>alert(1)</script>")).toBeUndefined();
    expect(sanitizeLink("vbscript:msgbox(1)")).toBeUndefined();
    expect(sanitizeLink("file:///etc/passwd")).toBeUndefined();
  });

  it("drops a scheme hidden behind whitespace or control characters", () => {
    expect(sanitizeLink(" java\nscript:alert(1)")).toBeUndefined();
    expect(sanitizeLink("\u0000javascript:alert(1)")).toBeUndefined();
    expect(sanitizeLink("jav\u0009ascript:alert(1)")).toBeUndefined();
  });

  it("keeps http, https and mailto links", () => {
    expect(sanitizeLink("https://example.com/a?b=1#c")).toBe("https://example.com/a?b=1#c");
    expect(sanitizeLink("http://example.com")).toBe("http://example.com");
    expect(sanitizeLink("mailto:dev@example.com")).toBe("mailto:dev@example.com");
    expect(sanitizeLink("  https://example.com  ")).toBe("https://example.com");
  });

  it("drops non-URL hrefs and missing hrefs", () => {
    expect(sanitizeLink(undefined)).toBeUndefined();
    expect(sanitizeLink("")).toBeUndefined();
    expect(sanitizeLink("#section")).toBeUndefined();
    expect(sanitizeLink("/relative/path")).toBeUndefined();
    expect(sanitizeLink("//example.com")).toBeUndefined();
  });
});

describe("isFenceClosed", () => {
  it("treats text without fences as closed", () => {
    expect(isFenceClosed("")).toBe(true);
    expect(isFenceClosed("plain **markdown**\n\nwith `inline code`")).toBe(true);
  });

  it("is false while a fence is still streaming", () => {
    expect(isFenceClosed("```js\ncode")).toBe(false);
    expect(isFenceClosed("text\n```js\ncode\n```\nmore\n```ts\nstill going")).toBe(false);
  });

  it("is true once the fence is closed", () => {
    expect(isFenceClosed("```js\ncode\n```")).toBe(true);
    expect(isFenceClosed("```js\ncode\n```\n\nafter")).toBe(true);
    expect(isFenceClosed("~~~\nx\n~~~")).toBe(true);
  });

  it("requires the closing fence to be at least as long as the opener", () => {
    expect(isFenceClosed("````js\ncode\n```")).toBe(false);
    expect(isFenceClosed("````js\ncode\n````")).toBe(true);
  });

  it("does not treat a longer closing marker or trailing text as a close", () => {
    expect(isFenceClosed("```js\ncode\n````")).toBe(true);
    expect(isFenceClosed("```js\ncode\n``` not closed")).toBe(false);
  });
});

describe("htmlSrcDoc", () => {
  it("injects the CSP meta at the top of the document", () => {
    const doc = htmlSrcDoc("<p>hi</p>");
    expect(doc.startsWith('<meta http-equiv="Content-Security-Policy"')).toBe(true);
    expect(doc).toContain("default-src 'none'");
    expect(doc).toContain("style-src 'unsafe-inline'");
    expect(doc).toContain("script-src 'unsafe-inline'");
    expect(doc).toContain("connect-src 'none'");
    expect(doc.endsWith("<p>hi</p>")).toBe(true);
  });

  it("leaves the html untouched so interactive previews keep working", () => {
    const code = '<button onclick="this.textContent=\'ok\'">go</button><script>1</script>';
    expect(htmlSrcDoc(code)).toContain(code);
  });

  it("isolates the preview in a sandbox without same-origin", () => {
    expect(HTML_PREVIEW_SANDBOX).toBe("allow-scripts");
    expect(HTML_PREVIEW_SANDBOX).not.toContain("allow-same-origin");
    expect(HTML_PREVIEW_CSP).not.toContain("allow-same-origin");
  });
});

describe("sanitizeSchema", () => {
  it("drops every unsafe tag and every event handler", () => {
    for (const tag of ["script", "iframe", "object", "form", "style"]) {
      expect(sanitizeSchema.tagNames ?? []).not.toContain(tag);
      expect(sanitizeSchema.strip ?? []).toContain(tag);
    }
    expect(JSON.stringify(sanitizeSchema.attributes)).not.toContain("on");
  });

  it("allows only http, https and mailto hrefs", () => {
    expect(sanitizeSchema.protocols?.href).toEqual(["http", "https", "mailto"]);
  });

  it("keeps className on code and pre for highlight.js", () => {
    expect(sanitizeSchema.attributes?.code).toContain("className");
    expect(sanitizeSchema.attributes?.pre).toContain("className");
  });
});
