import { useState } from "react";
export type Slot = "morning" | "afternoon" | "evening";
export const requests = [
  { name: "Aster", at: "09:00", start: 540, end: 585 },
  { name: "Oriole", at: "09:30", start: 570, end: 615 },
  { name: "Loft", at: "11:00", start: 660, end: 705 },
  { name: "Fern", at: "14:30", start: 870, end: 915 },
] as const;
type Invitation = (typeof requests)[number];
const times = { morning: [540, 720], afternoon: [720, 1020], evening: [1020, 1200] } as const;

export function useSampleSchedule() {
  const [view, show] = useState<"inbox" | "schedule" | "replies">("schedule");
  const [slot, setSlot] = useState<Slot>("morning");
  const [priority, setPriority] = useState<Invitation>(requests[0]);
  const [from, until] = times[slot];
  const inside = (r: Invitation) => r.start >= from && r.end <= until;
  // The four sample invitations last 45 minutes. The chosen one wins a clash.
  const accepted: Invitation[] = [];
  for (const r of [priority, ...requests.filter((item) => item !== priority)]) {
    if (inside(r) && !accepted.some((a) => a.start < r.end && a.end > r.start)) accepted.push(r);
  }
  return {
    view,
    show,
    slot,
    setSlot,
    priority,
    setPriority,
    accepted,
    inside,
    reset: () => {
      show("schedule");
      setSlot("morning");
      setPriority(requests[0]);
    },
  };
}
