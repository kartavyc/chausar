import { describe, expect, it } from "vitest";
import { panelMemory } from "@/shell/panel-layout";

describe("side-panel memory", () => {
  it("keeps the tab order and group selection while dropping transient panes on navigation", () => {
    const memory = panelMemory();
    const file = { key: "file:example", title: "Draft", kept: true };
    const settings = { key: "agent-settings:example", title: "Agent settings", kept: true };
    memory.save({
      key: "side-question:example",
      beside: 0,
      groups: [
        {
          id: 0,
          tabs: [file, { key: "side-question:example", title: "Ask something on the side", kept: true }],
          active: "side-question:example",
        },
        {
          id: 1,
          tabs: [settings, { key: "chat-panes:example", kept: false }],
          active: settings.key,
        },
      ],
    });
    expect(memory.load()?.groups).toEqual([
      { id: 0, tabs: [file], active: file.key },
      { id: 1, tabs: [settings], active: settings.key },
    ]);
  });

  it("allocates separate layout and draft storage for a different room", () => {
    const first = panelMemory();
    first.notes.set("run:example", { note: "Working note" });
    first.save({ key: null, groups: [] });
    const second = panelMemory();
    expect(second.load()).toBeUndefined();
    expect(second.notes.size).toBe(0);
  });
});
