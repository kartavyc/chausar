import { useQueryClient } from "@tanstack/react-query";
import { createContext, type ReactNode, use } from "react";
import { type Output, type Sender, useHas, useOp, useSignal, useWorkspace } from "@/engine";
import { useMay } from "@/shell/role";

type Colours = Output<"people.chat_colours">;
const ColoursContext = createContext<Colours | undefined>(undefined);

export function useChatColourChanges(op: "people.chat_colours" | "direct.people", enabled: boolean) {
  const { id } = useWorkspace();
  const client = useQueryClient();
  useSignal(enabled ? id : null, (signal) => {
    if (signal.kind !== "chat_colours_changed" || signal.workspace_id !== id) return;
    const query = { queryKey: [op, id, {}], exact: true };
    // A signal can arrive while a request with an older snapshot is in flight.
    void client.cancelQueries(query).then(() => client.invalidateQueries(query));
  });
}

export function useMemberChatColours() {
  const has = useHas("people.chat_colours");
  const may = useMay("people.chat_colours");
  const enabled = has && may;
  useChatColourChanges("people.chat_colours", enabled);
  const { data, error, refetch } = useOp(
    "people.chat_colours",
    {},
    { enabled, topics: ["devices", "workspaces"], every: 30_000 },
  );
  return { data: enabled && !error ? data : undefined, error, refetch };
}

export function MemberChatColours({ children }: { children: ReactNode }) {
  const { data } = useMemberChatColours();
  return <ColoursContext value={data}>{children}</ColoursContext>;
}

export function useMemberChatTint(sender: Sender, workspace: string) {
  const colours = use(ColoursContext);
  const current = useWorkspace();
  if (!colours || workspace !== current.id) return;
  if (sender.kind === "owner") return colours.owner;
  if (sender.kind === "person" && Object.hasOwn(colours.members, sender.device_id)) {
    return colours.members[sender.device_id];
  }
}
