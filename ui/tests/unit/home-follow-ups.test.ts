import { expect, it } from "vitest";
import { defaults, lists, tomorrow, withinHours, type Space } from "@/features/home/follow-up-model";

it("limits Today across workspaces, pins first and evaluates meetings and snoozes on their own dates", () => {
  const now = Date.parse("2026-03-08T04:30:00Z");
  const space = (zone: string): Space => ({
    key: zone,
    zone,
    name: "Team",
    workspace: "same",
    local: false,
    server: { id: zone, name: "Office", available: true },
    decisions: [],
    contributors: [],
    items: [
      { topic: "meeting", title: "Morning review", ref: "review", at: now + 3600000, ends: now + 7200000 },
      { topic: "unread", title: "New notes", ref: "notes", at: now - 100 },
    ],
  });
  const west = space("America/New_York"),
    east = space("Asia/Kolkata");
  west.items.push({ topic: "pinned", title: "Old brief", ref: "pin", at: now - 86400000 });
  const first = lists([west, east], now);
  expect(first.today.map((r) => r.item.ref)).toEqual(["pin", "review", "notes"]);
  expect(first.today[1]?.space).toBe(east);
  west.decisions.push({ ref: "pin", at: now, until: tomorrow(west.zone, now) });
  expect(lists([west], now).today.map((r) => r.item.ref)).toEqual(["notes"]);
  expect(lists([west], now + 1800000).today.map((r) => r.item.ref)).toEqual(["pin", "review", "notes"]);
  expect(lists([west], now + 1800000).history[0]?.item.ref).toBe("pin");
  west.items = [];
  expect(lists([west], now).history).toEqual([]);
});

it("allows alerts only in the chosen device interval, including overnight, and pauses on equal hours", () => {
  const at = (h: number, m: number) => new Date(2026, 1, 1, h, m);
  const hours = { ...defaults, alerts: true, from: "21:30", to: "05:00" };
  expect(withinHours(hours, at(21, 29))).toBe(false);
  expect(withinHours(hours, at(21, 30))).toBe(true);
  expect(withinHours(hours, at(4, 59))).toBe(true);
  expect(withinHours(hours, at(5, 0))).toBe(false);
  expect(withinHours({ ...hours, to: "21:30" }, at(23, 0))).toBe(false);
  expect(withinHours(defaults, at(12, 0))).toBe(false);
  expect(withinHours({ ...defaults, alerts: true }, at(12, 0))).toBe(true);
});
