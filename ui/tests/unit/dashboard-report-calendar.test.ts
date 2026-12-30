import { expect, it } from "vitest";
import { calendarDates, calendarLines, withCalendar } from "@/features/dashboards/report-calendar";

it("uses seven inclusive local dates across months and leap days", () => {
  expect(calendarDates("2028-02-29", "day")).toEqual({ from: "2028-02-29", to: "2028-02-29" });
  expect(calendarDates("2028-03-01", "status")).toEqual({ from: "2028-02-24", to: "2028-03-01" });
  expect(calendarDates("2026-12-30", "meeting")).toEqual({ from: "2026-12-30", to: "2027-01-05" });
});

it("regenerates only the chosen old calendar line, with plain words and no review keys", () => {
  const en = "- Calendar · 2026-12-30 10:00";
  const hi = "- कैलेंडर · 2026-12-30 10:30";
  const old = ["# Workshop", en, "My words", hi, "- Inbox · Proof", en].join("\n");
  expect(calendarLines(old)).toEqual([hi]);
  const row = {
    key: "private-key",
    revision: "private-revision",
    title: "Private supplier https://example.test",
    overlaps: true,
    slot: "2026-12-30 12:00 – 13:00 · Asia/Kolkata (UTC+05:30)",
    label: "Calendar",
    heading: "Scheduled times",
    note: "Take [samples](sheet)\n# <item>\u202E",
    replace: hi,
  };
  const next = withCalendar(old, [row]);
  expect(next).toBe(
    old.replace(hi, "- Calendar · " + row.slot + " · Take \\[samples\\]\\(sheet\\) \\# \\<item\\>"),
  );
  expect(next).not.toMatch(/private|https|\u202e/i);
  expect(withCalendar(old, [])).toBe(old);
});
