import { BookOpen } from "lucide-react";
import { defineFeature } from "@/shell/feature";

export default defineFeature({
  id: "playbooks",
  title: "Playbooks",
  icon: BookOpen,
  group: "run",
  order: 28,
  path: "/playbooks",
  keywords: ["service", "business", "playbook", "deliver", "template"],
  needs: ["market.search", "market.installed", "playbooks.installation", "playbooks.preview"],
  routes: { "/playbooks": () => import("./screen") },
});
