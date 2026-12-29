import { expect, it } from "vitest";
import type { Agent, Entry, File, LinkedFolder, Me } from "@/contracts";
import { childOf, inFolder, mayBrowse, sharedWith } from "@/features/files/agent-scope";
import { moveTarget, sameEntry } from "@/features/files/library";

const workspace = "bakery";
const file = {
  workspace_id: workspace,
  id: "file_bread",
  version: 1,
  name: "Bread.md",
  path: "Agents/Riya/Orders/Bread.md",
  state: "live",
  sha256: "a".repeat(64),
} as File;
const folder = (path: string, id = "a") =>
  ({ kind: "folder", path, name: path.split("/").at(-1), folder_ids: [id.repeat(32)] }) as Entry;

it("requires the selected workspace and operation even when the home workspace is unrestricted", () => {
  const reader: Me = {
    role: "member",
    device_id: "desk",
    workspaces: [workspace, "shop"],
    may: ["files.list", "files.search"],
  };
  expect(mayBrowse(reader, workspace, "files.search")).toBe(true);
  expect(mayBrowse(reader, workspace, "files.preview")).toBe(false);
  expect(mayBrowse({ ...reader, agents: { a: "view" } }, workspace)).toBe(false);
  expect(mayBrowse(reader, "neighbour")).toBe(false);
  expect(mayBrowse(undefined, workspace)).toBe(false);
  expect(mayBrowse({ role: "owner", workspaces: [] }, workspace)).toBe(false);
  expect(mayBrowse({ role: "owner" }, workspace)).toBe(true);
});

it("isolates root listings and nested search hits, including similar agent names and stale files", () => {
  expect(childOf(folder("Accounts"), "", workspace)).toBe(true);
  expect(childOf(folder("Other/Accounts"), "", workspace)).toBe(false);
  expect(inFolder(file, "Agents/Riya", workspace)).toBe(true);
  expect(inFolder(file, "Agents/Riya", "elsewhere")).toBe(false);
  expect(inFolder({ ...file, state: "trashed" }, "Agents/Riya", workspace)).toBe(false);
  for (const path of [
    "Agents/Riya Kapoor/Bread.md",
    "Agents/Riya/../Bread.md",
    "Agents/Riya/Other.md",
    "Agents/Riya/Old\\Bread.md",
  ])
    expect(inFolder({ ...file, path }, "Agents/Riya", workspace)).toBe(false);
  expect(inFolder({ ...file, path: "Linked/Kitchen/Bread.md" }, "", workspace)).toBe(false);
});

it("moves within managed folders only and detects replacements before the path-based move", () => {
  const source = folder("Books");
  expect(moveTarget(source, "Archive/April")).toBe("Archive/April/Books");
  expect(moveTarget(folder("Quotes/April"), "")).toBe("April");
  for (const path of ["", "Books", "books/April", "Linked/Clients", "agents/Lee", "Else/../April"])
    expect(moveTarget(source, path)).toBeUndefined();
  expect(moveTarget(folder("Linked/Clients"), "Books")).toBeUndefined();
  expect(sameEntry(source, folder("Books", "b"))).toBe(false);
  expect(sameEntry(source, folder("Books"))).toBe(true);
  const entry: Entry = {
    kind: "file",
    path: file.name,
    name: file.name,
    size: 1,
    modified: 1,
    file: { ...file, path: file.name },
  };
  expect(sameEntry(entry, entry)).toBe(true);
  for (const change of [
    { id: "replacement" },
    { version: 2 },
    { workspace_id: "elsewhere" },
    { sha256: "b".repeat(64) },
  ])
    expect(sameEntry(entry, { ...entry, file: { ...entry.file!, ...change } })).toBe(false);
});

it("names only active teammates with the same explicit grant in the selected workspace", () => {
  const link: LinkedFolder = {
    name: "Orders",
    path: "Linked/Orders",
    disk_path: "/fixture/orders",
    created_at: 1,
  };
  const me = {
    id: "ira",
    dir: "Agents/Ira",
    workspace_id: workspace,
    state: "active",
    extra_dirs: [link.disk_path],
  } as Agent;
  const teammate = { ...me, id: "riya", dir: "Agents/Riya" };
  const team: Agent[] = [
    me,
    teammate,
    { ...teammate, id: "hidden", hidden: true },
    { ...teammate, id: "archived", state: "archived" },
    { ...teammate, id: "elsewhere", workspace_id: "other" },
    { ...teammate, id: "similar", extra_dirs: [link.disk_path + "-old"] },
  ];
  expect(sharedWith(me, link, team)).toEqual([teammate]);
  expect(sharedWith({ ...me, extra_dirs: [] }, link, team)).toEqual([]);
});
