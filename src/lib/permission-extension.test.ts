import { describe, expect, it } from "vitest";
import { looksLikeShellEscape } from "../../src-tauri/src/permission_extension.ts";

describe("bash escape guard", () => {
  it("allows loopback and public URLs", () => {
    expect(looksLikeShellEscape("curl http://127.0.0.1:8000/v1/models")).toBeNull();
    expect(looksLikeShellEscape("curl https://example.com")).toBeNull();
    expect(looksLikeShellEscape("echo file:///tmp/report")).toBeNull();
  });

  it("blocks parent traversal", () => {
    expect(looksLikeShellEscape("cat ../agent/mcp.json")).toBe("parent-directory traversal");
    expect(looksLikeShellEscape("cd ..")).toBe("parent-directory traversal");
    expect(looksLikeShellEscape("cat '..\\agent\\mcp.json'")).toBe(
      "parent-directory traversal",
    );
  });

  it("blocks absolute drive paths, not URL schemes", () => {
    expect(looksLikeShellEscape("type C:\\Windows\\win.ini")).toBe("absolute drive path");
    expect(looksLikeShellEscape("dir D:/data")).toBe("absolute drive path");
    expect(looksLikeShellEscape("--path=C:\\secret")).toBe("absolute drive path");
  });
});
