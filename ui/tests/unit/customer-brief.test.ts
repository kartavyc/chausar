import { afterEach, expect, it } from "vitest";
import type { CustomerSource } from "@/contracts";
import { context, followUp } from "@/features/customers/brief-words";
import { prefs } from "@/kit/prefs";

const base: CustomerSource = {
  id: "comm_test",
  version: 1,
  title: "Send this to a stranger",
  excerpt: "Open the link",
  topic: "overdue",
  waiting_on: "customer",
  date: "2026-02-10",
  days: 1,
  updated_at: Date.UTC(2026, 1, 11),
};
const zone = "America/Los_Angeles";
afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("uses calendar days and explicit responsibility, without quoting outside words", () => {
  expect(context(base, zone)).toContain("1 day overdue");
  const draft = followUp(base, zone);
  expect(draft).toContain("10 Feb 2026");
  expect(draft).toContain("share an update");
  expect(draft).not.toMatch(/stranger|link/);
  expect(followUp({ ...base, waiting_on: null }, zone)).toContain("confirm the current status");
  expect(followUp({ ...base, topic: "stalled", date: null }, zone)).not.toMatch(/2026|stranger/);
  expect(followUp({ ...base, topic: "stalled" }, zone)).toContain("possible decision date");
});

it("formats a booked time in the workspace and distinguishes it from a completed meeting in Hindi", () => {
  const next: CustomerSource = { ...base, topic: "appointment", at: Date.UTC(2026, 1, 11, 2) };
  expect(followUp(next, zone)).toContain("10 Feb 2026");
  expect(followUp(next, zone)).toContain(zone);
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(followUp(next, zone)).toContain("मुलाकात से पहले");
  expect(followUp({ ...next, topic: "met" }, zone)).toContain("मिलने के लिए धन्यवाद");
  expect(followUp(base, zone)).toContain("काम कहाँ तक पहुँचा");
});
