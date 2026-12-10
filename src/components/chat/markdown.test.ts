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

  it("shows the source of an html fence while it is still streaming", () => {
    // A live `srcDoc` would restart the half-written script on every chunk.
    const streaming = render("```html\n<button>go</button>");
    expect(streaming).not.toContain("<iframe");
    expect(streaming).not.toContain("Content-Security-Policy");
    expect(streaming).toContain("&lt;button&gt;go&lt;/button&gt;");

    // Once the fence closes the preview is mounted exactly as before.
    const closed = render("```html\n<button>go</button>\n```");
    expect(closed).toContain("<iframe");
    expect(closed).toContain("Content-Security-Policy");
  });

  it("does not mount the mermaid preview while its fence is streaming", () => {
    const streaming = render("```mermaid\ngraph TD; A-->B");
    expect(streaming).not.toContain("mermaid-svg");
    expect(streaming).toContain("Mermaid");
    expect(render("```mermaid\ngraph TD; A-->B\n```")).toContain("mermaid-svg");
  });

  it("renders fenced openui blocks progressively while streaming and interactively when closed", () => {
    const program = [
      'root = Card([kpis, btn], "Q4 Summary", "Live metrics")',
      'kpis = Stack([rev], "horizontal", "md")',
      'rev = Metric("Revenue", "$1.42M", "+14%", "success")',
      'btn = Button("Drill down", @ToAssistant("Show EMEA"), "default")',
    ].join("\n");

    const closed = render("```openui\n" + program + "\n```");
    expect(closed).toContain("Q4 Summary");
    expect(closed).toContain("$1.42M");
    expect(closed).toContain("Drill down");

    // Open fence streams progressively instead of hiding behind a source-only wall.
    const streaming = render('```openui\nroot = Card([rev], "Live Card")\nrev = Metric("Rev", "42');
    expect(streaming).toContain("Live Card");
    expect(streaming).toContain("42");
  });
});
