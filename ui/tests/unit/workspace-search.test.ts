import { afterAll, beforeAll, expect, it, vi } from "vitest";
import type { Me } from "@/contracts";
import { Engine } from "@/engine";
import dashboards from "@/features/dashboards";
import files from "@/features/files";
import { features } from "@/shell/features";
import { resolveWorkspaceHit, resources, searchResource, workspaceCall } from "@/shell/search-resources";

const workspace = "ws_proof";
const viewer = { role: "viewer", workspaces: [workspace] } satisfies Me;
const supported = new Set([
  "dashboards.list",
  "dashboards.get",
  "dashboards.data",
  "files.search",
  "files.list",
  "files.get",
  "files.preview",
  "files.write",
]);
const file = {
  id: "file_proof",
  workspace_id: workspace,
  name: "Proof.txt",
  path: "Studio/Proof.txt",
  state: "live",
};
const board = {
  id: "board_proof",
  title: "Print reports",
  pages: [{ id: "page_proof", title: "Coloured proofs", widgets: [] }],
};
const active = { id: workspace, state: "active" };

beforeAll(() => features.push(dashboards, files));
afterAll(() => {
  features.splice(features.length - 2, 2);
});

function fixture() {
  const engine = new Engine({ url: "http://127.0.0.1:3", token: "fixture" });
  const reply: Record<string, unknown> = {
    "people.me": viewer,
    "workspaces.list": [active],
    "files.search": [{ file }],
    "files.get": file,
    "dashboards.list": [board],
    "dashboards.get": board,
  };
  const rpc = vi.spyOn(engine, "call").mockImplementation(async (op) => {
    if (!Object.hasOwn(reply, op)) throw Error(op);
    return reply[op] as never;
  });
  const cancel = new AbortController();
  return { call: workspaceCall(engine, workspace, cancel.signal), cancel, reply, rpc };
}

it("offers only resources whose search and opening reads are permitted", () => {
  expect(resources(supported, viewer).map((r) => r.op)).toEqual(["dashboards.list", "files.search"]);
  const limited = { ...viewer, may: ["files.search", "files.list", "files.preview"] };
  expect(resources(supported, limited)).toEqual([]);
});

it("uses the destination workspace for every file read and opens the file at its current path", async () => {
  const { call, cancel, reply, rpc } = fixture();
  const finder = resources(supported, viewer).find((r) => r.op === "files.search")!;
  const [hit] = await searchResource(call, finder, "Proof");
  reply["files.get"] = { ...file, path: "New folder/Proof.txt" };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBe(
    "/files?path=New+folder&file=file_proof",
  );
  expect(rpc.mock.calls.map(([op, input, options]) => [op, input, options?.workspace])).toEqual([
    ["files.search", { query: "Proof", limit: 8 }, workspace],
    ["people.me", {}, workspace],
    ["workspaces.list", {}, workspace],
    ["files.get", { id: file.id }, workspace],
  ]);
  expect(rpc.mock.calls.every(([, , options]) => options?.signal === cancel.signal)).toBe(true);

  reply["files.get"] = { ...file, state: "trashed" };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
  reply["files.get"] = { ...file, workspace_id: "ws_other" };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
});

it("refuses a stale hit when the device loses access, the workspace is held or the page is removed", async () => {
  const { call, reply, rpc } = fixture();
  const finder = resources(supported, viewer).find((r) => r.op === "dashboards.list")!;
  const [hit] = await searchResource(call, finder, "Coloured proofs");
  expect(hit?.to).toBe("/dashboards/board_proof?page=page_proof");
  reply["people.me"] = { ...viewer, may: ["dashboards.list"] };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
  reply["people.me"] = { ...viewer, workspaces: [] };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
  reply["people.me"] = viewer;
  reply["workspaces.list"] = [{ ...active, state: "held" }];
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
  expect(rpc.mock.calls.some(([op]) => op === "dashboards.get")).toBe(false);
  reply["workspaces.list"] = [active];
  reply["dashboards.get"] = { ...board, pages: [] };
  await expect(resolveWorkspaceHit(call, hit!, workspace, supported)).resolves.toBeUndefined();
});

it("discards an opening read that answers after the search is cancelled", async () => {
  const { call, cancel, rpc } = fixture();
  const finder = resources(supported, viewer).find((r) => r.op === "files.search")!;
  const [hit] = await searchResource(call, finder, "Proof");
  const result = Promise.withResolvers<typeof file>();
  const requested = Promise.withResolvers<void>();
  rpc.mockImplementation(async (op) => {
    if (op === "people.me") return viewer as never;
    if (op === "workspaces.list") return [active] as never;
    if (op !== "files.get") throw Error(op);
    requested.resolve();
    return result.promise as never;
  });
  const opening = resolveWorkspaceHit(call, hit!, workspace, supported);
  await requested.promise;
  cancel.abort();
  result.resolve(file);
  await expect(opening).rejects.toMatchObject({ name: "AbortError" });
});

it("keeps dashboard matches beyond the first page within the permitted workspace", async () => {
  const { call, reply } = fixture();
  reply["dashboards.list"] = Array.from({ length: 9 }, (_, i) => ({
    id: `board_${i}`,
    title: `Report ${i}`,
    pages: [{ id: `page_${i}`, title: "Monthly review", widgets: [] }],
  }));
  const finder = resources(supported, viewer).find((r) => r.op === "dashboards.list")!;
  const hits = await searchResource(call, finder, "Monthly review");
  expect(hits).toHaveLength(9);
  expect(hits[8]?.to).toBe("/dashboards/board_8?page=page_8");
});
