import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { File, ReadOut } from "@/contracts";
import type { Result } from "@/features/chat/results";
import { checkedText, type FileResult, textVersions, versionKey } from "@/features/chat/result-versions";
import { ResultComparison } from "@/features/chat/result-comparison";
import { prefs } from "@/kit/prefs";

const reads = vi.hoisted(() => vi.fn());
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "studio" }),
  opQuery: (_: unknown, ws: string, op: string, input: unknown) => {
    reads(ws, op, input);
    return {};
  },
}));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQuery: ({ queryKey }: { queryKey: string[] }) => {
    const version = JSON.parse(queryKey[3]!)[2];
    return { data: version === 1 ? "First draft" : version === 2 ? "<script>change()</script>" : null };
  },
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, title, actions }: { children: ReactNode; title: string; actions: ReactNode }) => (
    <div>
      {title}
      {children}
      {actions}
    </div>
  ),
  IconButton: ({ label }: { label: string }) => <button>{label}</button>,
  Select: ({ label }: { label: string }) => <select aria-label={label} />,
  Time: () => null,
}));

const original = prefs.get();
afterEach(() => {
  reads.mockClear();
  prefs.set(original);
});
function saved(version: number): FileResult {
  return {
    kind: "file",
    key: "result-" + version,
    message: "msg-" + version,
    at: version,
    sender: { kind: "agent", agent_id: "writer" },
    action: "save",
    file: {
      type: "file",
      name: "Plan.md",
      file_id: "file_plan",
      version,
      mime: "text/markdown",
      size: 4,
      sha256: "a".repeat(64),
    },
  };
}

test("a moved file keeps its source save and confirmed digest across many messages", () => {
  const first = saved(1);
  const moved = {
    ...first,
    action: "move" as const,
    key: "move",
    message: "moved",
    file: { ...first.file, name: "Budget.md" },
  };
  const data: Result[] = [
    moved,
    { ...first, file: { ...first.file, sha256: undefined } },
    ...Array.from({ length: 85 }, (_, i) => saved(i + 2)),
  ];
  const versions = textVersions(data, "file_plan");
  expect(versions).toHaveLength(86);
  expect(versions[0]?.file.version).toBe(86);
  expect(versions.at(-1)).toEqual(first);
  expect(versionKey(first)).not.toBe(versionKey(moved));
  expect(versionKey(first)).not.toBe(versionKey({ ...first, key: "edited" }));
});

test("unbound paths, unrelated namesakes, duplicate conflicts and invalid versions cannot be compared", () => {
  const one = saved(1);
  const data: Result[] = [
    { ...one, kind: "change", path: "Plan.md" },
    { ...one, file: { ...one.file, file_id: "file_other" } },
    { ...one, file: { ...one.file, file_id: "../Plan.md" } },
    { ...one, file: { ...one.file, version: null } },
    { ...one, file: { ...one.file, mime: "application/pdf" } },
    saved(-1),
    saved(0),
    saved(1.5),
    saved(2),
    { ...saved(2), file: { ...saved(2).file, sha256: "b".repeat(64) } },
    saved(4),
    { ...saved(4), file: { ...saved(4).file, size: 987 } },
  ];
  expect(textVersions(data, "file_plan")).toEqual([]);
  expect(textVersions(data, "../Plan.md")).toEqual([]);
});

test("reads require the requested revision in the active workspace, complete text and live delivery state", () => {
  const item = saved(1);
  const file: File = {
    ...item.file,
    id: item.file.file_id,
    workspace_id: "studio",
    state: "live",
    path: "Plan.md",
    sha256: item.file.sha256!,
    by: "owner",
    created_at: 1,
    updated_at: 1,
  };
  const read: ReadOut = { file, text: "₹1" };
  expect(checkedText("studio", item, read)).toBe("₹1");
  for (const change of [
    { version: 2 },
    { id: "file_other" },
    { workspace_id: "elsewhere" },
    { sha256: "b".repeat(64) },
    { draft: true },
    { missing: ["signature"] },
    { withheld: "review" },
    { size: 2 },
    { state: "trashed" as const },
  ])
    expect(checkedText("studio", item, { ...read, file: { ...file, ...change } })).toBeNull();
  for (const text of [null, undefined, "₹", "abc\0"])
    expect(checkedText("studio", item, { ...read, text })).toBeNull();
  expect(
    checkedText(
      "studio",
      { ...item, file: { ...item.file, size: 0 } },
      { file: { ...file, size: 0 }, text: "" },
    ),
  ).toBe("");
});

function render(versions: FileResult[]) {
  return renderToStaticMarkup(
    <ResultComparison chat="chat" versions={versions} back={vi.fn()} source={vi.fn()} />,
  );
}
test("comparison reads only the two recorded versions by id and renders changes as inert text", () => {
  const html = render([saved(2), saved(1)]);
  expect(reads.mock.calls).toEqual(
    [1, 2].map((version) => ["studio", "files.read", { id: "file_plan", version, encoding: "text" }]),
  );
  expect(html).toContain("First draft");
  expect(html).toContain("&lt;script&gt;change()");
  expect(html).toContain("Go to message for version 1");
  expect(html).toContain("Go to message for version 2");
});
test("a missing revision hides both sides and never substitutes a newer file or an empty edit", () => {
  prefs.set({ ...original, language: "hi" });
  const html = render([saved(9), saved(2), saved(1)]);
  expect(html).toContain("संस्करण 9 उपलब्ध नहीं है");
  expect(html).toContain("संस्करण 2 के संदेश पर जाएँ");
  expect(html).not.toContain("change()");
  expect(reads).toHaveBeenCalledTimes(2);
});
test("oversized versions do not trigger file reads", () => {
  const big = saved(2);
  big.file.size = 1_000_000;
  expect(render([big, saved(1)])).toContain("too long to compare");
  expect(reads).not.toHaveBeenCalled();
});

test("missing sources, mismatched files and pending access checks never start a comparison", () => {
  const other = saved(2);
  other.file.file_id = "file_other";
  expect(render([other, saved(1)])).toContain("file history changed");
  expect(render([saved(1)])).toContain("file history changed");
  renderToStaticMarkup(
    <ResultComparison chat="chat" checking versions={[saved(2), saved(1)]} back={vi.fn()} source={vi.fn()} />,
  );
  expect(reads).not.toHaveBeenCalled();
});
