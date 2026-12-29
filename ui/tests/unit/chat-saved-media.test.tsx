import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval, Generation, Message, Part } from "@/contracts";
import type { FilePart, ToolPart } from "@/engine";
import { GeneratedMedia, approvedMedia, mediaReferences } from "@/features/chat/generated-media";
import { SaveMedia, pinnedMedia, sameAttachment } from "@/features/chat/save-media";
import { linkedAsset } from "@/features/content/asset-link";

const reader = vi.hoisted(() => ({ owner: true, allowed: true, failed: false, supported: true }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useHasAll: () => reader.supported,
  useWorkspace: () => ({ id: "ws_shop", state: "active" }),
  // Emulate cached data remaining after access was withdrawn or a refresh failed.
  useOp: () => ({ data: record, error: reader.failed ? { code: "denied" } : null }),
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => reader.allowed, useOwner: () => reader.owner }));
vi.mock("@/features/chat/attached", () => ({ AssetCard: ({ id }: { id: string }) => <p>{id}</p> }));
afterEach(() => {
  Object.assign(reader, { owner: true, allowed: true, failed: false, supported: true });
});

const record = {
  id: "gen_tea",
  kind: "image",
  state: "done",
  asset_ids: ["ast_first", "ast_second", "ast_first"],
} as Generation;
const step: ToolPart = {
  type: "tool",
  name: "content.generation_get",
  state: "done",
  title: "Check tea poster",
  call: "check",
  input: { id: record.id },
  output: { ...record, asset_ids: ["ast_spoof"], url: "https://example.invalid/image" },
};
const file: FilePart = {
  type: "file",
  file_id: "file_tea",
  version: 1,
  name: "Tea.png",
  size: 50,
  sha256: "a".repeat(64),
  mime: "image/png",
};
const message = {
  id: "msg_one",
  workspace_id: "ws_shop",
  conversation_id: "chat_1",
  sender: { kind: "agent", agent_id: "ag_tea" },
  state: "complete",
  updated_at: 20,
  run_id: "run_one",
  parts: [step, file],
} as Message;

it("only resolves a completed media tool with a consistent local reference", () => {
  const placed = {
    ...step,
    name: "content.generate",
    output: { generation: record, needs_confirmation: false },
  };
  const orders = (...parts: Part[]) => [...mediaReferences(parts).orders.values()];
  expect(orders(step, placed, step)).toEqual([{ id: record.id, kind: "image" }]);
  for (const change of [
    { state: "waiting" },
    { state: "failed" },
    { name: "mcp.other.generate" },
    { input: { id: "gen_other" } },
    { output: JSON.stringify(record) },
    { output: { ...record, kind: "voice" } },
    { output: { ...record, id: "https://example.invalid" }, input: { id: "https://example.invalid" } },
    { ...placed, output: { generation: record, needs_confirmation: true } },
  ] as Partial<ToolPart>[])
    expect(orders({ ...step, ...change })).toEqual([]);
});

it("only follows a completed approval from the same workspace, agent and run", () => {
  const approval = {
    state: "done",
    tool: "content.generate",
    actor: { kind: "agent", agent_id: "ag_tea", run_id: "run_one" },
    workspace_id: "ws_shop",
    result: { generation: record, needs_confirmation: false },
  } as Approval;
  expect(approvedMedia(approval, message)).toEqual({ id: "gen_tea", kind: "image" });
  expect(approvedMedia({ ...approval, state: "failed" }, message)).toBeUndefined();
  expect(approvedMedia({ ...approval, tool: "content.generate_quote" }, message)).toBeUndefined();
  expect(approvedMedia(approval, { ...message, workspace_id: "ws_other" })).toBeUndefined();
  expect(approvedMedia(approval, { ...message, run_id: "run_other" })).toBeUndefined();
  expect(
    approvedMedia(approval, { ...message, sender: { kind: "agent", agent_id: "ag_other" } }),
  ).toBeUndefined();
});

it("uses live output IDs once, skips existing cards, and drops stale results on denial or change", () => {
  const render = (parts: Part[]) => renderToStaticMarkup(<GeneratedMedia message={{ ...message, parts }} />);
  const parts: Part[] = [step, { type: "card", kind: "asset", id: "ast_second" }];
  expect(render(parts)).toBe("<p>ast_first</p>");
  expect(render([])).toBe("");
  reader.failed = true;
  expect(render(parts)).not.toContain("ast_first");
  reader.failed = false;
  reader.allowed = false;
  expect(render(parts)).toBe("");
  reader.allowed = true;
  reader.supported = false;
  expect(render(parts)).toBe("");
});

it("treats signed asset links only as references in this workspace and version", () => {
  const path = "/files/ast_tea?ws=ws_shop&link=lnk_old&v=1&exp=1&sig=expired";
  expect(linkedAsset(path, "ws_shop")).toBe("ast_tea");
  expect(linkedAsset(path + "&download=1", "ws_shop")).toBe("ast_tea");
  expect(linkedAsset(path, "ws_elsewhere")).toBeUndefined();
  for (const other of [
    "https://example.invalid" + path,
    "/" + path,
    path + "#extra",
    path + "&ws=ws_shop",
    path + "&redirect=elsewhere",
    path.replace("v=1", "v=2"),
    path.replace("ast_", "file_"),
    path.replace("ast_tea", "ast_tea%2f.."),
    path.split("&sig")[0]!,
  ])
    expect(linkedAsset(other, "ws_shop")).toBeUndefined();
});

it("saves only a pinned supported attachment from the unchanged agent reply for its owner", () => {
  expect(pinnedMedia(file)).toBe(true);
  for (const change of [
    { version: null },
    { sha256: null },
    { size: 17 * 1024 * 1024 },
    { mime: "image/svg+xml" },
  ])
    expect(pinnedMedia({ ...file, ...change })).toBe(false);
  expect(sameAttachment(message, message, 1, file)).toBe(true);
  for (const change of [
    { updated_at: 21 },
    { workspace_id: "ws_elsewhere" },
    { conversation_id: "chat_2" },
    { parts: [file] },
    { parts: [step, { ...file, version: 2 }] },
  ])
    expect(sameAttachment(message, { ...message, ...change }, 1, file)).toBe(false);
  reader.owner = false;
  expect(renderToStaticMarkup(<SaveMedia message={message} file={file} part={1} />)).toBe("");
});
