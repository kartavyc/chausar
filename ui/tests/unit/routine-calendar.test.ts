import { expect, test } from "vitest";
import { scheduleFile } from "../../src/features/routines/calendar";
test("export only distinct upcoming starts with safe multilingual titles, stable IDs and UTC times", () => {
  const now = Date.parse("2026-12-26T18:59:59+05:30");
  const item = {
    at: now + 1000,
    title: "A, B;\r\nATTENDEE:test\\more " + "नमस्ते ".repeat(12),
    routine_id: "example",
  };
  const data = scheduleFile(
    [item, item, { ...item, at: now - 1 }, { ...item, routine_id: null, workflow_id: "example" }],
    now,
  )!;
  expect(data.match(/BEGIN:VEVENT/g)).toHaveLength(2);
  expect(data).toContain("DTSTART:20261226T133000Z");
  expect(data).toContain("TRANSP:TRANSPARENT");
  expect(data).not.toContain("\r\nATTENDEE");
  expect(data.replaceAll("\r\n ", "")).toContain(
    "SUMMARY:A\\, B\\;\\nATTENDEE:test\\\\more " + "नमस्ते ".repeat(12),
  );
  for (const line of data.split("\r\n"))
    expect(new TextEncoder().encode(line).length).toBeLessThanOrEqual(75);
  expect(scheduleFile([item], now + 2000)).toBeNull();
});

test("two separate workflow starts can share a wall time without losing either", () => {
  const item = { workflow_id: "check", at: 1700000000000, title: "Review", trigger_id: "one" };
  const data = scheduleFile(
    [item, item, { ...item, trigger_id: "two" }, { ...item, trigger_id: "ran", outcome: "done" }],
    item.at - 1,
  );
  expect(data?.match(/BEGIN:VEVENT/g)).toHaveLength(2);
  expect(data).toContain("UID:w-check.one-");
  expect(data).toContain("UID:w-check.two-");
});

test("calendar days follow the selected zone at a year boundary and late suggestions stay on their day", async () => {
  const { dayReader, weekOf, shift, proposedTime } = await import("../../src/features/routines/week-days");
  const moment = Date.parse("2026-12-31T18:42Z");
  const here = dayReader("Asia/Kolkata")(moment);
  const there = dayReader("America/New_York")(moment);
  expect(here).toBe(shift(there, 1));
  expect(weekOf(here).days[0]).toBe(Date.parse("2026-12-28T00:00Z"));
  expect(proposedTime(here, moment, "Asia/Kolkata")).toBe("2027-01-01T00:42");
  expect(proposedTime(there, moment, "Asia/Kolkata")).toBeUndefined();
  expect(proposedTime(here, Date.parse("2027-01-01T18:26Z"), "Asia/Kolkata")).toBeUndefined();
  expect(proposedTime(shift(here, 1), moment, "Asia/Kolkata")).toBe("2027-01-02T09:00");
});
