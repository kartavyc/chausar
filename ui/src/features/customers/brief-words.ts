import type { CustomerSource } from "@/contracts";
import { t, tn } from "@/i18n";
import { clock, date } from "@/kit";

// A due date is already a calendar day. The device's time zone must not move it.
const day = (s: string) => date(Date.parse(s + "T00:00:00Z"), { timeZone: "UTC", year: true });

function appointment(at: number, timeZone: string) {
  return [date(at, { timeZone, year: true }), clock(at, { timeZone }), timeZone].join(" ");
}

export function waiting(who: string | undefined | null) {
  if (who === "us") return t("Waiting on us");
  if (who === "customer") return t("Waiting on the customer");
  if (who === "third_party") return t("Waiting on a third party");
}

export function context(s: CustomerSource, zone: string) {
  const due = s.date && day(s.date);
  const updated = date(s.updated_at, { timeZone: zone, year: true });
  switch (s.topic) {
    case "appointment":
    case "met":
      return [
        s.topic === "met" ? t("Appointment held") : t("Next appointment"),
        s.at != null && appointment(s.at, zone),
      ];
    case "deal":
    case "stalled":
      return [
        s.topic === "stalled" && s.days != null
          ? t("Deal unchanged for {n} days", { n: s.days })
          : t("Open deal"),
        due && t("Expected close {date}", { date: due }),
        t("Updated {date}", { date: updated }),
      ];
    case "kept":
    case "note":
    case "evidence":
      return [
        s.topic === "kept" ? t("Commitment kept") : s.topic === "note" ? t("Note") : t("Evidence"),
        t("Updated {date}", { date: updated }),
      ];
    default:
      return [
        s.topic === "missed" && t("Marked missed"),
        s.days && tn(s.days, "1 day overdue", "{n} days overdue"),
        s.topic === "due_today" ? t("Due today") : due && t("Due {date}", { date: due }),
        waiting(s.waiting_on),
      ];
  }
}

// Only calendar values and known states go into a draft. Never treat record text as advice,
// guess a recipient or assume that a scheduled appointment took place.
export function followUp(s: CustomerSource, zone: string) {
  const hello = t("Hello,") + "\n\n";
  if (s.topic === "appointment" && s.at != null)
    return (
      hello +
      t("Ahead of our appointment on {when}, is there anything you’d like to cover or have me prepare?", {
        when: appointment(s.at, zone),
      })
    );
  if (s.topic === "met" && s.at != null)
    return (
      hello +
      t("Thank you for meeting on {date}. Which next step would be most useful to you?", {
        date: date(s.at, { timeZone: zone, year: true }),
      })
    );
  if (s.topic === "deal" || s.topic === "stalled")
    return s.date
      ? hello +
          t(
            "I have {date} in my notes as a possible decision date. Does that timing still work, or should we revisit it?",
            { date: day(s.date) },
          )
      : hello + t("Would you like to discuss next steps, or would it be better to check back later?");
  if (!s.date) return "";
  const intro = hello + t("I’m checking in about the item due on {date}.", { date: day(s.date) });
  const question =
    s.waiting_on === "customer"
      ? t("Could you share an update or let me know if you need anything from me?")
      : s.waiting_on === "us"
        ? t("Is there anything you’d like us to prioritise on our side?")
        : t("Could we confirm the current status and what should happen next?");
  return [intro, question].join(" ");
}
