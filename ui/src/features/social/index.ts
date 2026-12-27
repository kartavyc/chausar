import { CalendarClock } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/** Posts for a client's social accounts: written, said yes to as they are, posted once, or posted by hand. */
export default defineFeature({
  id: "social",
  title: "Posts",
  icon: CalendarClock,
  path: "/posts",
  keywords: [
    "posts",
    "social media",
    "instagram",
    "facebook",
    "schedule posts",
    "content calendar",
    "linkedin",
  ],
  needs: ["social.month", "social.schedule", "social.approve"],
  routes: { "/posts": () => import("./screen") },
});
