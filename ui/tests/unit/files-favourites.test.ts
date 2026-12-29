import { expect, it } from "vitest";
import type { Me } from "@/contracts";
import { favouriteLimit, movedFolder, preferenceKey, preferences } from "@/features/files/favourites";

const server = { id: "desk", name: "North shop", url: "http://localhost:4111", token: "fixture-login" };
const reader: Me = { role: "member", device_id: "fictional-desk" };
const a = "a".repeat(32),
  b = "b".repeat(32),
  c = "c".repeat(32);
const workspace = "ws_" + a;

it("isolates device, login, origin, host, reader and role without storing an address or credentials", async () => {
  const key = await preferenceKey(server, reader);
  expect(key).toMatch(/^chausar\.library\.[0-9a-f]{64}$/);
  expect(await preferenceKey({ ...server, name: "Renamed" }, reader)).toBe(key);
  for (const other of [
    preferenceKey({ ...server, id: "separate" }, reader),
    preferenceKey({ ...server, url: "https://localhost:4111" }, reader),
    preferenceKey({ ...server, token: "replacement-login" }, reader),
    preferenceKey({ ...server, login: { key: "second", number: 2 } }, reader),
    preferenceKey(server, { ...reader, device_id: "second" }),
    preferenceKey(server, { ...reader, role: "viewer" }),
    preferenceKey(server, { role: "owner", host_owner: true }),
  ])
    expect(await other).not.toBe(key);
  expect(await preferenceKey(server, { role: "owner" })).toBeUndefined();
  expect(await preferenceKey({ ...server, token: "" }, reader)).toBeUndefined();
});

it("keeps only bounded engine identifiers and discards paths, unknown fields and orphaned disclosure state", () => {
  const file = { workspace, id: "file_" + a };
  const folder = { workspace, id: a + "." + b, agent: "agt_" + c };
  const bad = [
    null,
    false,
    [],
    { ...file, workspace: "North" },
    { ...file, agent: "Team" },
    { ...file, id: "Bills/May.txt" },
    { ...file, id: "file_" + a + "/x" },
    { ...file, id: Array(9).fill(a).join(".") },
    { ...file, name: "private" },
    file,
    folder,
    { ...folder, id: b },
  ];
  expect(
    preferences({ items: bad as (typeof file)[], collapsed: ["North", workspace, workspace, "ws_" + b] }),
  ).toEqual({ items: [file, folder], collapsed: [workspace] });
  const items = Array.from({ length: 100 }, (_, i) => ({
    workspace,
    id: "file_" + i.toString(16).padStart(32, "0"),
  }));
  expect(preferences({ items }).items).toHaveLength(favouriteLimit);
});

it("updates the reviewed folder and its descendants only in the workspace where they moved", () => {
  const items = [
    { workspace, id: a },
    { workspace, id: a + "." + b },
    { workspace: "ws_" + c, id: a },
    { workspace, id: "file_" + a },
  ];
  const moved = movedFolder({ items, collapsed: [workspace] }, workspace, a, c);
  expect(moved.items.map((f) => f.id)).toEqual([c + "." + a, c + "." + a + "." + b, a, "file_" + a]);
  expect(movedFolder(moved, workspace, c + "." + a, "")).toEqual({ items, collapsed: [workspace] });
});
