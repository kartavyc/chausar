import { Sparkle } from "lucide-react";
import { defineFeature } from "@/shell/feature";
import { First, useFirstStart } from "./first";

/** The first start: choose the AI, then straight to work. */
export default defineFeature({
  id: "start",
  title: "Choose an AI",
  icon: Sparkle,
  path: "/start",
  needs: ["providers.list"],
  first: { useNeeded: useFirstStart, Screen: First },
  routes: { "/start": () => import("./first") },
});
