import { describe, expect, it } from "vitest";
import { diffStatSummary, folderBasename } from "./composer-context-bar";

describe("composer-context-bar helpers", () => {
  it("extracts folder basenames from Windows and POSIX paths", () => {
    expect(folderBasename("C:\\Users\\mgnrk\\Desktop\\Vmeste-Harness")).toBe("Vmeste-Harness");
    expect(folderBasename("C:\\Users\\mgnrk\\Desktop\\Vmeste-Harness\\")).toBe("Vmeste-Harness");
    expect(folderBasename("/workspace/apps/g-harness/")).toBe("g-harness");
    expect(folderBasename("project")).toBe("project");
  });

  it("extracts the final summary line from git diff --stat", () => {
    expect(diffStatSummary("")).toBeNull();
    expect(diffStatSummary("   \n  ")).toBeNull();
    expect(
      diffStatSummary(
        " src/a.ts | 4 ++--\n src/b.ts | 2 ++\n 2 files changed, 4 insertions(+), 2 deletions(-)\n",
      ),
    ).toBe("2 files changed, 4 insertions(+), 2 deletions(-)");
  });
});
