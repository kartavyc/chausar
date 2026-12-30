import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { go } from "@/shell/router";

export type Side = "left" | "right";
export type DockSize = "small" | "normal" | "large";
export type Displays = {
  revision: number;
  displays: ("main" | "left" | "right" | "above" | "below")[];
  selected: number;
  stale: boolean;
};
type Placement = {
  size: DockSize;
  side: Side;
  profile: string;
  choice?: { revision: number; index: number };
};
type Command =
  | { action: "open"; key?: string }
  | { action: "hide" | "close" }
  | { action: "full"; chat?: string; destination?: { server: string; workspace: string; agent: string } }
  | { action: "place"; placement: Placement };
type Native = {
  webview?: { getCurrentWebview(): { label: string } };
  core?: { invoke?: (name: string, command: Command) => Promise<Displays | null> };
};
const invoke = () => (window.__TAURI__ as Native | undefined)?.core?.invoke;
export const hasDock = () => Boolean(invoke());

export function agentWindowId() {
  const label = (window.__TAURI__ as Native | undefined)?.webview?.getCurrentWebview().label;
  return label?.match(/^compact-([a-f0-9]{64})$/)?.[1];
}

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

// Keep moves in order even when a screen change races a size change or a
// switch of workspace. The Mac only sees a local preference key for this scope.
let moves = Promise.resolve();
export function placeDock(scope: string, placement: Omit<Placement, "profile">) {
  const run = invoke();
  const move = moves.then(async () => {
    if (!run) return;
    const bytes = new TextEncoder().encode("chausar.dock.display.v1." + scope);
    const hash = await crypto.subtle.digest("SHA-256", bytes);
    const profile = Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
    return run("agent_dock", { action: "place", placement: { ...placement, profile } });
  });
  moves = move.then(
    () => {},
    () => {},
  );
  return move;
}
