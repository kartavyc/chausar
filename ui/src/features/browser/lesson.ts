import type { WorkflowDefinition } from "@/contracts";
import type { Output } from "@/engine";

export type RecordedStep = Output<"browser.steps">[number];
import { t } from "@/i18n";

// A demonstration is a checklist, never a replay payload. Do not carry key
// values, typed text, selectors, labels, URL paths, page content or filenames.
export type Action = "open" | "click" | "input" | "scroll" | "choose" | "back" | "upload" | "key" | "stop";
export type LessonStep = { action: Action; site?: string };
export function site(url: string) {
  try {
    const u = new URL(url);
    if (["http:", "https:"].includes(u.protocol) && /^[a-z0-9.-]{1,100}$/i.test(u.hostname))
      return u.hostname;
  } catch {
    /* a malformed address is omitted */
  }
  return undefined;
}
export function recordedStep(s: Pick<RecordedStep, "action" | "url">): LessonStep {
  const op = (s.action as { op?: unknown } | null)?.op;
  switch (op) {
    case "browser.open":
    case "browser.navigate":
      return { action: "open", site: site(s.url) };
    case "browser.click":
      return { action: "click" };
    case "browser.type":
      return { action: "input" };
    case "browser.select":
      return { action: "choose" };
    case "browser.upload":
      return { action: "upload" };
    case "browser.scroll":
      return { action: "scroll" };
    case "browser.back":
      return { action: "back" };
    case "browser.press":
      return { action: "key" };
    default:
      return { action: "stop" };
  }
}
export function actionName(k: Action) {
  switch (k) {
    case "open":
      return t("Open the site");
    case "input":
      return t("Fill a field");
    case "choose":
      return t("Choose an option");
    case "key":
      return t("Use a key");
    case "click":
      return t("Click a control");
    case "scroll":
      return t("Scroll the page");
    case "back":
      return t("Go back");
    case "upload":
      return t("Ask for the file");
    case "stop":
      return t("Stop for review");
  }
}
export const limit = 40;

export function routine(name: string, prompt: string): WorkflowDefinition {
  return {
    nodes: [
      {
        id: "start",
        kind: "trigger",
        config: { on: "manual" },
        title: t("Start by hand"),
        position: { x: 0, y: 0 },
      },
      { id: "lesson", kind: "agent", title: name, config: { prompt }, position: { x: 0, y: 135 } },
      { id: "end", kind: "end", title: t("Done"), position: { x: 0, y: 270 } },
    ],
    edges: [
      { from: "start", to: "lesson" },
      { from: "lesson", to: "end" },
    ],
  };
}
