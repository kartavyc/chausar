import { expect, it } from "vitest";
import { periodOf } from "../../src/features/settings/usage-dates";
it("uses workspace day boundaries across clock changes and half hours", () => {
  for (const [date, zone, hours] of [
    ["2026-03-08", "America/New_York", 23],
    ["2026-11-01", "America/New_York", 25],
    ["2026-03-08", "Asia/Kolkata", 24],
  ] as const) {
    const d = periodOf("today", Date.parse(date), zone, "", "")!;
    expect(d.to - d.from).toBe(hours * 3600000);
    if (zone === "Asia/Kolkata") expect(new Date(d.from).toISOString()).toBe("2026-03-07T18:30:00.000Z");
  }
});
it("limits custom dates, rejects gaps and includes leap days", () => {
  const period = (a: string, b: string) => periodOf("custom", Date.parse("2028-04-14"), "Europe/Paris", a, b);
  expect(period("2028-02-28", "2028-03-01")?.days).toBe(3);
  for (const [a, b] of [
    ["2028-02-29", "2028-04-15"],
    ["2028-02-31", "2028-03-01"],
    ["2028-02-10", "2028-02-09"],
    ["2027-12-01", "2028-04-01"],
  ] as const)
    expect(period(a, b)).toBeUndefined();
});
