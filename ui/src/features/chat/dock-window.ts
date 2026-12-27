import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { go } from "@/shell/router";

export type Side = "left" | "right";
export type DockSize = "small" | "normal" | "large";
type Command =
  | { action: "open" | "hide" }
  | { action: "full"; chat?: string }
  | { action: "place"; size: DockSize; side: Side };
type Native = { core?: { invoke?: (name: string, command: Command) => Promise<void> } };
const invoke = () => (window.__TAURI__ as Native | undefined)?.core?.invoke;
export const hasDock = () => Boolean(invoke());

export function dockWindow(command: Command, onError?: () => void) {
  const run = invoke();
  if (run) {
    void run("agent_dock", command).catch(() => {
      onError?.();
      toast(t("Could not change the agent dock. Try opening it again."));
    });
    return;
  }
  if (command.action === "full") go(command.chat ? "/chat/" + encodeURIComponent(command.chat) : "/chat");
  if (command.action === "hide") go("/");
}
