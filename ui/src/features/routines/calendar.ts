import type { WeekEntry } from "@/contracts";

// An imported copy, not a subscription. No agent instructions, account details
// or links to local servers belong in another calendar.
const stamp = (ms: number) =>
  new Date(ms)
    .toISOString()
    .replace(/[-:]/g, "")
    .replace(/\.\d{3}Z$/, "Z");
const escapeText = (s: string) =>
  s
    .replace(/[\\,;]/g, "\\$&")
    .replace(/\r\n|[\r\n]/g, "\\n")
    .replace(/\p{Cc}/gu, " ");
const bytes = new TextEncoder();
function fold(line: string) {
  let length = 0,
    out = "";
  for (const character of line) {
    const n = bytes.encode(character).length;
    if (length + n > 75) {
      out += "\r\n ";
      length = 1;
    }
    out += character;
    length += n;
  }
  return out;
}

export function scheduleFile(entries: WeekEntry[], now: number) {
  const lines = [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Chausar//Weekly schedule//EN",
    "CALSCALE:GREGORIAN",
  ];
  const seen = new Set<string>();
  for (const item of entries) {
    const key = item.routine_id ? "r-" + item.routine_id : item.workflow_id ? "w-" + item.workflow_id : null;
    if (!key || item.outcome || item.at < now) continue;
    const trigger = item.trigger_id ? "." + encodeURIComponent(item.trigger_id) : "";
    const id = encodeURIComponent(key) + trigger + "-" + item.at + "@chausar.local";
    if (seen.has(id)) continue;
    seen.add(id);
    lines.push(
      "BEGIN:VEVENT",
      "UID:" + id,
      "DTSTAMP:" + stamp(now),
      "DTSTART:" + stamp(item.at),
      "TRANSP:TRANSPARENT",
      "SUMMARY:" + escapeText(item.title),
      "END:VEVENT",
    );
  }
  if (!seen.size) return null;
  lines.push("END:VCALENDAR");
  return lines.map(fold).join("\r\n") + "\r\n";
}

export function downloadSchedule(entries: WeekEntry[], now: number) {
  const data = scheduleFile(entries, now);
  if (!data) return;
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([data], { type: "text/calendar;charset=utf-8" }));
  a.download = "chausar-week.ics";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
}
