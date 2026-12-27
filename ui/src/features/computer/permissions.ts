import type { Output } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

type Permissions = Output<"computer.status">["permissions"];

export function controlPermissionIssue(permissions: Permissions) {
  if (permissions.control) return null;
  const guide = permissions.guidance.find((g) =>
    ["accessibility", "session", "wayland"].includes(g.permission),
  );
  return guide ? said(guide.steps) : t("Check Computer control in Settings on the computer running Chausar.");
}

export function screenPermissionIssue(permissions: Permissions) {
  if (permissions.screen) return null;
  const guide = permissions.guidance.find((g) => ["screen_recording", "window"].includes(g.permission));
  return guide ? said(guide.steps) : t("Screen capture is unavailable on the computer running Chausar.");
}
