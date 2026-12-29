import { useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { localSigninOwner } from "@/features/browser/saved-signins-session";

type MainWindow = {
  core?: { invoke?: unknown };
  webview?: { getCurrentWebview?: () => { label: string } };
  window?: { getCurrentWindow?: () => { label: string } };
};

/** Offer only the installed host's main window. The existing editors check
 * the selected profile again and keep their own lock and retirement rules. */
export function useBrowserVaultAccess() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const native = window.__TAURI__ as (MainWindow & Window["__TAURI__"]) | undefined;
  const label = native?.webview?.getCurrentWebview?.().label;
  return Boolean(
    online &&
    workspace.state === "active" &&
    !me.error &&
    typeof native?.core?.invoke === "function" &&
    native.event?.listen &&
    label &&
    /^main(-\d+)?$/.test(label) &&
    label === native.window?.getCurrentWindow?.().label &&
    localSigninOwner(window.location, window.__CHAUSAR__, server, me.data, "named"),
  );
}
