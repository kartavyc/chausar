import { workspaceName } from "@/engine/workspace-name";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";

/** Match the switcher even when two shops have the same name. */
export function useBusinessName() {
  return workspaceName(useWorkspace(), useOp("workspaces.list", {}).data);
}

/**
 * Whether this window is on the computer the engine runs on. In a browser or on a phone elsewhere,
 * "this computer" would be the wrong one: the programs found, and the sign-ins, belong to the engine's.
 */
export function useEngineIsHere(): boolean {
  const server = useCurrentServer();
  return /^(localhost|127\.|\[::1\])/.test(new URL(server.url).host);
}

/** Connecting an AI is the owner's. A teammate is never put in front of the steps for it. */
export const useMayConnectAI = (): boolean => useMay("providers.connect");

/** The words for the engine's computer, from wherever it is said. */
export function useComputer() {
  const here = useEngineIsHere();
  return {
    here,
    on: here ? t("On this computer") : t("On the computer Chausar runs on"),
    looking: here ? t("Looking on this computer") : t("Looking on the computer Chausar runs on"),
    none: here
      ? t("None was found on this computer. Install one, or add a key.")
      : t("None was found on the computer Chausar runs on. Install one there, or add a key."),
    free: here
      ? t("Server on this computer. Some models run online or cost money.")
      : t("Server where Chausar runs. Some models run online or cost money."),
  };
}
export const ownerConnects = () => t("The owner still has to connect an AI.");
