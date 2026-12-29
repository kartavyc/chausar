import { expect, it, vi } from "vitest";
import type { Entry, File, Me } from "@/contracts";
import {
  recentIds,
  recentKey,
  remember,
  resolver,
  visitedFile,
  visitedFolder,
} from "@/features/files/library";

const server = { url: "http://localhost:8777", id: "local", token: "never-store-this", name: "Shop" };
const me: Me = { role: "member", device_id: "desk-1", workspaces: ["ws", "next"] };
const a = "a".repeat(32),
  b = "b".repeat(32),
  id = "file_" + b;
const file = { id, workspace_id: "ws", state: "live", path: "Quotes/आज.txt" } as File;
const entry = { kind: "file", file, path: file.path } as Entry;

it("keeps one recent list per computer, workspace, device and login, with no anonymous fallback", () => {
  const key = recentKey(server, "ws", me);
  expect(key).toBeTruthy();
  expect(key).not.toContain(server.token);
  expect(key).not.toContain(server.name);
  for (const other of [
    recentKey({ ...server, url: "https://localhost:8777" }, "ws", me),
    recentKey({ ...server, login: { key: "another", number: 2 } }, "ws", me),
    recentKey(server, "next", me),
    recentKey(server, "ws", { ...me, device_id: "desk-2" }),
    recentKey(server, "ws", { ...me, role: "viewer" }),
    recentKey(server, "ws", { role: "owner", host_owner: true }),
  ]) {
    expect(other).toBeTruthy();
    expect(other).not.toBe(key);
  }
  for (const denied of [
    undefined,
    { role: "owner" } as Me,
    { ...me, agents: {} },
    { ...me, may: ["files.list"] },
    { ...me, workspaces: ["other"] },
  ])
    expect(recentKey(server, "ws", denied)).toBeUndefined();
});

it("ignores paths and damaged rows, caps history and retains only the newest trail to each folder", () => {
  expect(recentIds([null, id, {}, file.path, "..", a, id, "file_../bad", a + "." + b])).toEqual([
    id,
    a,
    a + "." + b,
  ]);
  expect(recentIds({ ids: [id] })).toEqual([]);
  expect(remember([id, a + "." + b, a], b)).toEqual([b, id, a]);
  expect(recentIds(Array.from({ length: 99 }, (_, i) => i.toString(16).padStart(32, "0")))).toHaveLength(10);
  expect(visitedFile({ ...file, path: "linked/Old/item" }, id, "ws")).toBeUndefined();
});

it("checks both live ID and folder listing, rejecting wrong-workspace, replaced and trashed files", async () => {
  const list = vi.fn(async () => [entry]);
  for (const wrong of [
    { ...file, id: "file_" + a },
    { ...file, workspace_id: "other" },
    { ...file, state: "trashed" } as File,
  ]) {
    expect(await resolver("ws", async () => wrong, list)(id)).toBeUndefined();
  }
  expect(list).not.toHaveBeenCalled();
  expect(
    await resolver(
      "ws",
      async () => file,
      async () => [],
    )(id),
  ).toBeUndefined();
  expect(
    await resolver(
      "ws",
      async () => file,
      async () => [{ ...entry, file: { ...file, id: "file_" + a } }],
    )(id),
  ).toBeUndefined();
  expect((await resolver("ws", async () => file, list)(id))?.path).toBe(file.path);
  expect(list).toHaveBeenCalledWith("Quotes");
});

it("follows a renamed ancestor by identity and never a reused name or a link", async () => {
  const folder = (path: string, folder_ids: string[]) =>
    ({ kind: "folder", path, folder_ids }) as Entry & { folder_ids: string[] };
  const first = folder("Prices", [a]);
  const second = folder("Prices/चाय", [a, b]);
  const rows = vi.fn(async (path: string) => (path ? [second] : [first]));
  const resolve = resolver("ws", async () => file, rows);
  expect((await resolve(a))?.path).toBe("Prices");
  expect((await resolve(a + "." + b))?.path).toBe(second.path);
  expect(rows).toHaveBeenCalledTimes(2);
  expect(
    await resolver(
      "ws",
      async () => file,
      async () => [folder("Prices", [b])],
    )(a),
  ).toBeUndefined();
  expect(visitedFolder({ ...first, linked: true })).toBeUndefined();
  expect(visitedFolder(folder("Linked/Shop", [a, b]))).toBeUndefined();
});
