import { useLayoutEffect, useRef, useState } from "react";
import { asError, type Conversation, useCall, useEngine, useHas, useWorkspace } from "@/engine";
import { usePeople } from "@/features/agents/use-agents";
import { toastError } from "@/kit";
import { useCan } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { downloadChat } from "./record";
import { recordNames } from "./record-markdown";

export function useChatDownload(chat: Conversation, allowed: boolean) {
  const call = useCall();
  const engine = useEngine();
  const can = useCan();
  const hasPeople = useHas("people.list");
  const hasAgents = useHas("agents.list");
  const hasProviders = useHas("providers.list");
  const hasTasks = useHas("tasks.get");
  const hasProducts = useHas("messages.products");
  const { list } = usePeople();
  const workspace = useWorkspace().id;
  const { path } = usePlace();
  const current = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);

  useLayoutEffect(() => {
    const cancel = () => current.current?.abort();
    const unlisten = engine.onStatus(() => {
      if (engine.getStatus().state !== "online") cancel();
    });
    const unreset = engine.onReset(cancel);
    return () => {
      unlisten();
      unreset();
      cancel();
    };
  }, [engine, workspace, path, chat.id, allowed]);

  async function start() {
    if (
      !allowed ||
      chat.workspace_id !== workspace ||
      current.current ||
      engine.getStatus().state !== "online"
    )
      return;
    const controller = new AbortController();
    const { signal } = controller;
    current.current = controller;
    setBusy(true);
    try {
      const [agents, people, providers] = await Promise.all([
        hasAgents && can("agents.list") ? call("agents.list", { include_archived: true }, signal) : [],
        hasPeople && can("people.list") ? call("people.list", {}, signal) : hasPeople ? [] : (list ?? []),
        hasProviders && can("providers.list") ? call("providers.list", {}, signal) : [],
      ]);
      const labels = new Map(providers.filter((p) => p.id !== p.name).map((p) => [p.id, p.name]));
      await downloadChat(chat, call, recordNames(workspace, agents, people), signal, labels, {
        tasks: hasTasks && can("tasks.get"),
        products: hasProducts && can("messages.products"),
      });
    } catch (error) {
      const failure = asError(error);
      if (!signal.aborted && failure.code !== "cancelled") toastError(failure);
    } finally {
      // Also settle an in-flight roster read if its companion failed.
      controller.abort();
      current.current = null;
      setBusy(false);
    }
  }

  return { busy, start, cancel: () => current.current?.abort() };
}
