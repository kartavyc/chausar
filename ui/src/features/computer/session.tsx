import { Monitor, OctagonX } from "lucide-react";
import type { UseQueryResult } from "@tanstack/react-query";
import {
  useAction,
  useHas,
  useOp,
  useWorkspace,
  useChosenWorkspace,
  type EngineError,
  type Output,
} from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton } from "@/kit";
import { useOwner } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { viewLabel } from "./live";

/** Only session state is needed to draw the bar, never a picture or a window list. */
export function useComputerSessions(): UseQueryResult<Output<"computer.sessions">, EngineError> {
  const owner = useOwner();
  return useOp(
    "computer.sessions",
    {},
    {
      topics: [
        "settings",
        "computer_control",
        "computer_apps",
        "computer_views",
        "workspaces",
        "devices",
        "holds",
      ],
      enabled: !!owner,
    },
  );
}

export function ComputerSession({ separate = false }: { separate?: boolean }) {
  const owner = useOwner();
  const { path } = usePlace();
  const ws = useWorkspace().id;
  const sessions = useComputerSessions();
  const global = useHas("computer.sessions");
  const status = useOp(
    "computer.status",
    {},
    { topics: ["computer_control", "computer_apps"], enabled: !!owner && !global },
  );
  const stop = useAction("computer.stop");
  const all = useAction("computer.stop_all");
  const end = useAction("computer.view_end");
  const view = sessions.data?.view;
  const handoff = sessions.data?.handoff?.request;
  const active = sessions.data?.active[0];
  const current = handoff ?? view ?? active;
  const elsewhere = current && current.workspace_id !== ws;
  const state = global ? active?.state : status.data?.state;
  if (
    !owner ||
    path === "/settings/computer" ||
    (!handoff && !view && state !== "agent" && state !== "person")
  )
    return null;
  const label = handoff
    ? handoff.active
      ? t("Window control is active")
      : t("Window control requested")
    : view
      ? viewLabel(view.state)
      : active && elsewhere
        ? t("Computer in use in {workspace}", { workspace: active.workspace })
        : active?.reading_window
          ? t("Reading one window")
          : state === "person"
            ? t("Handed to you")
            : t("An agent is in control");
  return (
    <div
      className={
        separate
          ? "flex min-w-0 shrink-0 items-center justify-between gap-2 border-b border-line bg-accent-soft px-3 py-1"
          : "flex min-w-0 items-center gap-1"
      }
    >
      <Button
        size="sm"
        kind="ghost"
        aria-label={label}
        className="min-w-0 shrink! bg-accent-soft text-accent-text"
        onClick={() => go("/settings/computer")}
      >
        <Monitor size={15} aria-hidden />
        <span className="max-w-56 truncate">{label}</span>
      </Button>
      <IconButton
        icon={OctagonX}
        kind="danger"
        label={
          elsewhere ? t("Stop computer control in every workspace") : view ? t("Stop sharing") : t("Stop now")
        }
        disabled={stop.isPending || all.isPending || end.isPending}
        onClick={() => (elsewhere ? all.mutate({}) : view ? end.mutate({ id: view.id }) : stop.mutate({}))}
      />
    </div>
  );
}

export function ComputerHost() {
  const sessions = useComputerSessions();
  const ws = useWorkspace().id;
  const stop = useAction("computer.stop_all");
  const [, choose] = useChosenWorkspace();
  const active = sessions.data?.active ?? [];
  if (!active.length) return null;
  return (
    <section className="mb-4 space-y-2 rounded-xl border border-line p-4">
      {active
        .filter((item) => item.workspace_id !== ws)
        .map((item) => (
          <p key={item.workspace_id} className="break-words font-medium">
            {item.workspace} ·{" "}
            {item.reading_window
              ? t("Reading one window")
              : item.state === "person"
                ? t("Handed to you")
                : t("An agent is in control")}
            <span className="mt-1 block">
              <Button
                kind="plain"
                size="sm"
                onClick={() => {
                  choose(item.workspace_id);
                  go("/settings/computer", { replace: true });
                }}
              >
                {t("Manage in {workspace}", { workspace: item.workspace })}
              </Button>
            </span>
          </p>
        ))}
      <p className="text-sm text-fg2">
        {t("Stopping blocks computer tasks in all workspaces. Allow them again one workspace at a time.")}
      </p>
      <Button kind="danger" size="sm" icon={OctagonX} busy={stop.isPending} onClick={() => stop.mutate({})}>
        {t("Stop computer control in every workspace")}
      </Button>
    </section>
  );
}
