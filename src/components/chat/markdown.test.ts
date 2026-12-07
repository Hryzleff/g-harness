import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Markdown } from "./markdown";

const render = (content: string) => renderToStaticMarkup(createElement(Markdown, { content }));

describe("markdown pipeline smoke", () => {
  it("strips javascript links, raw html and event handlers", () => {
    const html = render(
      [
        "[bad](javascript:alert(1)) [ok](https://example.com/a)",
        "",
        '<script>alert("x")</script>',
        "",
        '<a href="https://example.com" onclick="alert(1)">raw</a>',
        "",
        '<img src="x" onerror="alert(1)">',
      ].join("\n"),
    );
    expect(html).not.toContain("javascript:");
    expect(html).not.toContain("<script");
    expect(html).not.toContain("onclick");
    expect(html).not.toContain("onerror");
    expect(html).toContain('href="https://example.com/a"');
    expect(html).toContain("<p>bad ");
    expect(html).not.toContain('href="javascript');
  });

  it("keeps the html preview interactive but sandboxed", () => {
    const html = render(
      '```html\n<button onclick="this.textContent=\'ok\'">go</button>\n<script>1</script>\n```',
    );
    expect(html).toContain('sandbox="allow-scripts"');
    expect(html).not.toContain("allow-same-origin");
    expect(html).toContain("Content-Security-Policy");
    expect(html).toContain("connect-src &#x27;none&#x27;");
    expect(html).toContain("onclick");
  });

  it("renders gfm tables, mermaid and an open fence without crashing", () => {
    expect(render("| a | b |\n| - | - |\n| 1 | 2 |")).toContain("<table");
    expect(render("```mermaid\ngraph TD; A-->B\n```")).toContain("Mermaid");
    expect(render("```js\nconst a = 1;")).toContain("<code");
  });

  it("highlights closed fences only", () => {
    expect(render("```js\nconst a = 1;\n```")).toContain("hljs");
    expect(render("```js\nconst a = 1;")).not.toContain("hljs");
  });
});
