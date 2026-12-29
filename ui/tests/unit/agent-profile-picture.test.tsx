import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval, File } from "@/contracts";
import { ProfilePictureReview } from "@/features/approvals/profile-picture";
import { pictureProblem } from "@/features/agents/workspace-portrait";
import { prefs } from "@/kit/prefs";

const { read, query } = vi.hoisted(() => ({ read: vi.fn(), query: vi.fn() }));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQuery: query,
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => "sample",
  useWorkspace: () => ({ id: "shop" }),
  opQuery: read,
}));
vi.mock("@/features/chat/workspace-context", () => ({
  useWorkspaceFiles: () => true,
  WorkspaceBrowse: () => null,
}));

const approval = {
  id: "approval-1",
  workspace_id: "shop",
  facts: { object_id: "agent-1", bound: "review-1" },
} as Approval;
const file = {
  id: "file-1",
  path: "Shop/leaf.png",
  mime: "image/png",
  size: 512 * 1024,
  state: "live",
} as File;
afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  prefs.set((p) => ({ ...p, language: "en" }));
});

it.each(["en", "hi"] as const)("only previews the bound crop and discards stale pixels in %s", (language) => {
  prefs.set((p) => ({ ...p, language }));
  const ready = vi.fn();
  const canvas = {
    toDataURL: () => "data:image/png;base64,cGl4ZWxz",
    getContext: () => ({
      canvas,
      createImageData: () => ({ data: new Uint8ClampedArray(96 * 96 * 4) }),
      putImageData: vi.fn(),
    }),
  };
  vi.stubGlobal("document", { createElement: () => canvas });
  const render = () => renderToStaticMarkup(<ProfilePictureReview approval={approval} ready={ready} />);
  const data = "28a041ff".repeat(96 * 96);
  query.mockReturnValue({ data });
  const html = render();
  expect(read).toHaveBeenCalledWith(
    "sample",
    "shop",
    "agents.portrait",
    {
      id: "agent-1",
      proposal_id: "approval-1",
      revision: "review-1",
    },
    expect.arrayContaining(["files", "policies"]),
  );
  expect(html).toContain(language === "hi" ? "प्रोफ़ाइल के लिए सुझाई गई तस्वीर" : "Proposed profile picture");
  expect(html).toContain("data:image/png;base64,cGl4ZWxz");
  for (const result of [
    { data, error: new Error() },
    { data: "file:///private.png" },
    { data: "https://example.invalid/leaf.png" },
  ]) {
    query.mockReturnValue(result);
    const stale = render();
    expect(stale).toContain(
      language === "hi" ? "तस्वीर की जाँच नहीं हो सकी" : "This picture could not be checked",
    );
    expect(stale).not.toContain("<img");
  }
  expect(ready).not.toHaveBeenCalled();
});

it("limits the workspace chooser to live, shareable pictures up to and including 512 KiB", () => {
  for (const mime of ["image/png", "image/jpeg", "image/webp"]) {
    expect(pictureProblem({ ...file, mime })).toBeUndefined();
  }
  for (const change of [
    { size: 0 },
    { size: file.size + 1 },
    { mime: "image/gif" },
    { mime: "image/svg+xml" },
    { draft: true },
    { missing: ["proof"] },
    { withheld: "Private" },
    { path: "Linked/Shop/leaf.png" },
    { path: "Shop/.private/leaf.png" },
  ]) {
    expect(pictureProblem({ ...file, ...change })).toBeTruthy();
  }
});
