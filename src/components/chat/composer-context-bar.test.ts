import { describe, expect, it } from "vitest";
import { folderBasename } from "./composer-context-bar";

describe("composer-context-bar helpers", () => {
  it("extracts folder basenames from Windows and POSIX paths", () => {
    expect(folderBasename("C:\\Users\\mgnrk\\Desktop\\Vmeste-Harness")).toBe("Vmeste-Harness");
    expect(folderBasename("C:\\Users\\mgnrk\\Desktop\\Vmeste-Harness\\")).toBe("Vmeste-Harness");
    expect(folderBasename("/workspace/apps/g-harness/")).toBe("g-harness");
    expect(folderBasename("project")).toBe("project");
  });
});
