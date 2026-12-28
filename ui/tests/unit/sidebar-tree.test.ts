import { describe, expect, it } from "vitest";
import { emptyLayout, readLayout, sidebarTree, type Layout, type SidebarChannel } from "@/shell/sidebar-tree";

const channel: SidebarChannel = {
  id: "news",
  kind: "group",
  state: "open",
  workspace_id: "here",
  title: "News",
  pinned: false,
  unread: 2,
};
function tree(layout: Partial<Layout>, chats: SidebarChannel[] = [channel]) {
  return sidebarTree({ ...emptyLayout, ...layout }, new Map(), "here", [], chats);
}

describe("personal sidebar layout", () => {
  it("keeps live entries reachable after corrupt, cyclic or overly deep preferences", () => {
    expect(readLayout("{")).toEqual(emptyLayout);
    expect(readLayout(JSON.stringify({ ...emptyLayout, folders: ["f:a", "f:a"] }))).toEqual(emptyLayout);
    const folders = ["f:a", "f:b", "f:c", "f:d"];
    for (const root of ["", "f:d", "f:gone"]) {
      const sidebar = tree({
        folders,
        parent: { "f:a": root, "f:b": "f:a", "f:c": "f:b", "f:d": "f:c", "c:news": "f:d" },
      });
      expect(sidebar.below("").map((e) => e.id)).toEqual(["c:news"]);
      for (const id of folders) expect(sidebar.path(id).length).toBeLessThanOrEqual(3);
    }
  });

  it("ignores stored pins without a matching visible group chat", () => {
    const prefs: Partial<Layout> = { pins: { "c:news": "top" } };
    for (const chats of [
      [],
      [{ ...channel, state: "archived" }],
      [{ ...channel, workspace_id: "elsewhere" }],
      [{ ...channel, kind: "direct" }],
    ] as SidebarChannel[][]) {
      expect(tree(prefs, chats).entries).toEqual([]);
    }
    const live = tree(prefs, [{ ...channel, title: "Renamed" }]);
    expect(live.rows("top").map((e) => e.label)).toEqual(["Renamed"]);
    expect(live.below("")).toEqual([]);
  });

  it("promotes even unavailable rows on deletion and keeps a top pin's return destination", () => {
    const original = tree({
      folders: ["f:a", "f:b"],
      parent: { "f:b": "f:a", "c:news": "f:b", "p:away": "f:b" },
      pins: { "c:news": "top", "p:away": "folder" },
    });
    const next = original.remove("f:b");
    expect(next.parent["p:away"]).toBe("f:a");
    const sidebar = tree(next);
    expect(sidebar.rows("top")).toHaveLength(1);
    const unpinned = tree(sidebar.move("c:news", sidebar.parent("c:news"), null));
    expect(unpinned.rows("f:a")).toHaveLength(1);
    expect(unpinned.pin("c:news")).toBeUndefined();
    expect(sidebar.remove("f:a").pins).toEqual({ "c:news": "top" });
  });

  it("moves a top pin into its return folder and preserves it between named folders", () => {
    let sidebar = tree({
      folders: ["f:proofs", "f:dispatch"],
      parent: { "c:news": "f:dispatch", "f:dispatch": "f:proofs" },
      pins: { "c:news": "top" },
      closed: ["all", "f:proofs", "f:dispatch", "people"],
    });
    expect(sidebar.canMove("c:news", "f:dispatch")).toBe(true);
    const moved = sidebar.move("c:news", "f:dispatch");
    expect(moved.closed).toEqual(["people"]);
    sidebar = tree(readLayout(JSON.stringify(moved)));
    expect(sidebar.rows("top")).toEqual([]);
    expect(sidebar.rows("f:dispatch").map((e) => e.id)).toEqual(["c:news"]);
    expect(sidebar.pin("c:news")).toBe("folder");
    expect(sidebar.canMove("c:news", "f:dispatch")).toBe(false);
    sidebar = tree(sidebar.move("c:news", "f:proofs"));
    expect(sidebar.rows("f:proofs").map((e) => e.id)).toEqual(["c:news"]);
    expect(sidebar.pin("c:news")).toBe("folder");
    sidebar = tree(sidebar.move("c:news", ""));
    expect(sidebar.rows("").map((e) => e.id)).toEqual(["c:news"]);
    expect(sidebar.pin("c:news")).toBeUndefined();
  });

  it("refuses a drop from a row that disappeared or is outside the active workspace", () => {
    const prefs: Layout = { ...emptyLayout, folders: ["f:proofs"], pins: { "c:news": "top" } };
    for (const chat of [
      { ...channel, state: "archived" },
      { ...channel, workspace_id: "elsewhere" },
    ] as const) {
      const sidebar = tree(prefs, [chat]);
      expect(sidebar.canMove("c:news", "f:proofs")).toBe(false);
      expect(sidebar.move("c:news", "f:proofs")).toEqual(prefs);
    }
  });
});
