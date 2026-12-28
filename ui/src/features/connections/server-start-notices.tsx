import { useLayoutEffect, useRef } from "react";
import { useCall, useEvents, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { dismissToast, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

export function ServerStartNotices() {
  const owner = useOwner() === true;
  const { id: workspace } = useWorkspace();
  const call = useCall();
  const session = useRef<{ controller: AbortController; notice?: { toast: number; server: string } } | null>(
    null,
  );
  useLayoutEffect(() => {
    const current = { controller: new AbortController() };
    session.current = current;
    return () => {
      current.controller.abort();
      if (session.current?.notice) dismissToast(session.current.notice.toast);
      session.current = null;
    };
  }, [call, owner, workspace]);

  useEvents((event) => {
    const current = session.current;
    if (!owner || !current || event.workspace_id !== workspace || event.topic !== "mcp_servers") return;
    if (event.kind !== "startup_failed") {
      const state = (event.data as { to?: unknown } | null)?.to;
      if (
        current.notice?.server === event.entity_id &&
        ((event.kind === "state" && (state === "ready" || state === "removed")) || event.kind === "updated")
      ) {
        dismissToast(current.notice.toast);
        current.notice = undefined;
      }
      return;
    }
    const { signal } = current.controller;
    // The event carries no diagnostic text. Recheck the saved server before
    // showing a notice, as it may have been removed, switched off or fixed.
    void call("mcp.list", {}, signal)
      .then((servers) => {
        const server = servers.find((s) => s.id === event.entity_id);
        if (
          signal.aborted ||
          !server?.enabled ||
          server.restricted ||
          server.asking ||
          server.offered?.current === false ||
          server.state !== "failed" ||
          server.transport.kind !== "stdio" ||
          !server.last_error
        )
          return;
        const id = toast({
          title: t("{name} could not start", { name: server.title }),
          about: said(server.last_error),
          about_key: "mcp-startup",
          tone: "trouble",
          stay: true,
          action: {
            label: t("Review tool server"),
            run: () => {
              if (!signal.aborted) openPanel("mcp", server.id);
            },
          },
        });
        current.notice = { toast: id, server: server.id };
      })
      .catch(() => {});
  });
  return null;
}
