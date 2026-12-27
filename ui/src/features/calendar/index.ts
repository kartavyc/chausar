import { CalendarDays } from "lucide-react";
import { defineFeature, inUse } from "@/shell/feature";

const DAY = 86_400_000;

/** The week and what is coming, across the built-in calendar and connected ones. */
export default defineFeature({
  id: "calendar",
  title: "Calendar",
  icon: CalendarDays,
  group: "run",
  path: "/calendar",
  keywords: ["calendar", "schedule", "meeting", "appointment", "booking", "free time", "agenda"],
  needs: ["calendar.events", "calendar.book"],
  inUse: inUse(
    "calendar.events",
    { from: Date.now() - 30 * DAY, to: Date.now() + 90 * DAY },
    (v) => v.length > 0,
  ),
  routes: { "/calendar": () => import("./screen") },
});
