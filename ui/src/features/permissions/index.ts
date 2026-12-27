import { ShieldCheck } from "lucide-react";
import { defineFeature } from "@/shell/feature";

export default defineFeature({
  id: "permissions",
  title: "Permissions",
  icon: ShieldCheck,
  path: "/permissions",
  keywords: ["allow", "always", "rules", "limits", "autonomy", "decisions"],
  needs: ["permissions.list", "permissions.remove"],
  routes: { "/permissions": () => import("./screen") },
});
