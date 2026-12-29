import { useLayoutEffect, useRef } from "react";
import { useCall, useEvents, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { dismissToast, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { checkFailure } from "./startup-recovery";

export function ServerStartNotices() {
  const owner = useOwner() === true;
  const { id: workspace } = useWorkspace();
  const call = useCall();
  const session = useRef<{
    controller: AbortController;
    reading?: { server: string };
    notice?: { toast: number; server: string };
  } | null>(null);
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
    const transition = event.data as { to?: unknown; reason?: unknown } | null;
    const state = transition?.to;
    // Local failures have a separate owner notice. HTTP checks use their
    // existing transition, but never use its text for display.
    const remote = event.kind === "state" && state === "failed" && !!transition?.reason;
    if ((event.kind === "state" && (state === "ready" || state === "removed")) || event.kind === "updated") {
      if (current.reading?.server === event.entity_id) current.reading = undefined;
      if (current.notice?.server === event.entity_id) {
        dismissToast(current.notice.toast);
        current.notice = undefined;
      }
    }
    if (!remote && event.kind !== "startup_failed") return;
    const { signal } = current.controller;
    // A newer check or a switch-off can invalidate an outstanding read.
    const reading = { server: event.entity_id };
    current.reading = reading;
    void call("mcp.list", {}, signal)
      .then((servers) => {
        const server = servers.find((s) => s.id === event.entity_id);
        if (signal.aborted || reading !== current.reading || !server || server.state !== "failed") return;
        if (remote !== (server.transport.kind === "http")) return;
        // Signing out deliberately also transitions a server to failed.
        if (
          remote &&
          !server.reconnect_epoch &&
          server.last_error === `${server.title} needs you to sign in.`
        )
          return;
        const failure = checkFailure(server);
        if (!failure) return;
        const id = toast({
          title: remote
            ? t("Could not check {name}", { name: server.title })
            : t("{name} could not start", { name: server.title }),
          about: said(failure.message),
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
