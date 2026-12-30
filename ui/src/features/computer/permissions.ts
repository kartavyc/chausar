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

export const macSteps = ["accessibility", "screen_recording"] as const;
export type MacStep = (typeof macSteps)[number];

// A locked desktop can mask both flags. A missing result is not a refusal,
// and "verified" describes adapter testing, not this owner's consent.
export function macPermission(p: Permissions | undefined, step: MacStep) {
  if (!p) return "unknown";
  if (p.platform !== "macos" || p.guidance.some((g) => g.permission === "session")) return "unavailable";
  const allowed = step === "accessibility" ? p.control : p.screen;
  if (allowed === true) return "allowed";
  const guide = p.guidance.find((g) => g.permission === step);
  if (allowed !== false || !guide) return "unknown";
  return guide.settings_url ? "linked" : "manual";
}
