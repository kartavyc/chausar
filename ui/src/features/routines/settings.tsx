import { useQuery } from "@tanstack/react-query";
import { ChevronRight, Pause, Pencil, Play, Trash2 } from "lucide-react";
import { useState } from "react";
import type { RoutineRow, Workspace } from "@/contracts";
import {
  type EngineError,
  opQuery,
  useAction,
  useCurrentServer,
  useEngine,
  useOp,
  useStatus,
  useWorkspace,
  WorkspaceScope,
} from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { handsLine, notOwners } from "@/features/workflows/hands";
import { useNames } from "@/features/workflows/names";
import { Reads } from "@/features/workflows/read-first";
import { locale, t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Input, Load, Segmented, Select, StateLabel, toast } from "@/kit";
import { Link } from "@/shell/router";
import { useOwner } from "@/shell/role";
import { useReportDestination } from "./destination";
import { EditRoutine } from "./edit";
import { CheckScriptReview } from "./script-review";
import { TOPICS, states, whenOf } from "./words";

type Filters = { search: string; state: string };

export function RoutineSettings() {
  const current = useWorkspace();
  const server = useCurrentServer();
  const online = useStatus().state === "online";
  const owner = useOwner();
  if (!owner || !online) return <p className="text-fg2">{t("Reconnect to review routines.")}</p>;
  return <Manager key={JSON.stringify([server.id, current.id])} current={current} />;
}

function Manager({ current }: { current: Workspace }) {
  const [scope, setScope] = useState("one");
  const [search, setSearch] = useState("");
  const [state, setState] = useState("all");
  const spaces = useOp("workspaces.list", {});
  const show = (ws: Workspace, all: Workspace[]) => (
    <WorkspaceScope key={ws.id} workspace={ws}>
      <Group
        hideEmpty={scope === "all"}
        label={workspaceName(ws, all)}
        search={search.trim().toLowerCase()}
        state={state}
      />
    </WorkspaceScope>
  );
  return (
    <div className="space-y-5">
      <header className="space-y-1">
        <h2 className="text-xl font-semibold tracking-tight narrow:hidden">{t("Routines")}</h2>
        <p className="text-fg2">{t("Review recurring work without switching workspaces.")}</p>
        <Link to="/routines" className="text-accent-text hover:underline break-words">
          {t("Open the schedule for {name}", { name: workspaceName(current, spaces.data) })}
        </Link>
      </header>
      <div className="flex flex-col gap-3">
        <Segmented
          className="self-start"
          label={t("Routine scope")}
          value={scope}
          onChange={setScope}
          options={[
            { value: "one", label: t("This workspace") },
            { value: "all", label: t("All workspaces") },
          ]}
        />
        <div className="flex flex-wrap gap-2">
          <Input
            type="search"
            aria-label={t("Find routines")}
            className="flex-1 min-w-40 narrow:basis-full"
            value={search}
            placeholder={t("Find a workspace, routine or instruction")}
            onChange={(e) => setSearch(e.target.value)}
          />
          <Select
            label={t("Routine status")}
            className="max-w-44"
            value={state}
            onChange={setState}
            options={[
              { value: "all", label: t("All statuses") },
              { value: "active", label: t("On") },
              { value: "failing", label: t("Not working") },
              { value: "running", label: t("In progress") },
              { value: "paused", label: t("Paused") },
              { value: "finished", label: t("Finished") },
            ]}
          />
        </div>
      </div>
      {scope === "one" ? (
        show(current, spaces.data ?? [current])
      ) : spaces.error ? (
        <ErrorNote error={spaces.error} onRetry={() => void spaces.refetch()} />
      ) : (
        <Load query={spaces}>
          {(list) => {
            const active = list.filter((w) => w.state === "active");
            return (
              <div className="space-y-5">
                {active
                  .toSorted(
                    (a, b) =>
                      Number(b.id === current.id) - Number(a.id === current.id) ||
                      a.name.localeCompare(b.name),
                  )
                  .map((w) => show(w, active))}
                <p role="status" className="hidden only:block text-fg2">
                  {search.trim() || state !== "all" ? t("No matching routines") : t("No routines yet")}
                </p>
              </div>
            );
          }}
        </Load>
      )}
    </div>
  );
}

function Group({ label, search, state, hideEmpty }: Filters & { label: string; hideEmpty: boolean }) {
  const ws = useWorkspace();
  const me = useOp("people.me", {});
  const owner = !me.error && me.data?.role === "owner";
  const list = useQuery<RoutineRow[], EngineError>({
    ...opQuery(useEngine(), ws.id, "routines.list", {}, TOPICS),
    enabled: owner,
    refetchOnMount: "always",
    gcTime: 0,
  });
  const [review, open] = useState<RoutineRow>();
  const rows = (list.data ?? [])
    .filter(
      (r) =>
        r.workspace_id === ws.id &&
        r.state !== "removed" &&
        (state === "all" || (state === "running" ? !!r.run_id : r.state === state)) &&
        (!search || [label, r.title, whenOf(r), ...r.reads].some((v) => v.toLowerCase().includes(search))),
    )
    .sort(
      (a, b) =>
        Number(b.state === "failing") - Number(a.state === "failing") ||
        (a.next_at ?? Infinity) - (b.next_at ?? Infinity) ||
        a.title.localeCompare(b.title),
    );
  const error = me.error ?? list.error;
  const ready = owner && !error && list.isFetchedAfterMount;
  // Keep a draft open if another operator's edit moves the row out of this filter.
  if (hideEmpty && ready && !rows.length && !review) return null;
  return (
    <section aria-label={label} className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <h3 className="font-semibold break-words min-w-0">{label}</h3>
        {ready && (
          <span className="text-xs text-fg2 shrink-0">{tn(rows.length, "1 routine", "{n} routines")}</span>
        )}
      </div>
      {error ? (
        <ErrorNote error={error} onRetry={() => void (me.error ? me.refetch() : list.refetch())} />
      ) : me.data && !owner ? (
        <p>{t("Only the owner can manage these routines.")}</p>
      ) : !ready ? (
        <p role="status" className="text-fg2">
          {t("Checking routines…")}
        </p>
      ) : rows.length === 0 ? (
        <p className="text-fg2">{list.data?.length ? t("No matching routines") : t("No routines yet")}</p>
      ) : (
        <div className="divide-y divide-line rounded-xl border border-line overflow-hidden">
          {rows.map((r) => (
            <button
              type="button"
              key={r.id}
              className="flex w-full items-center text-left gap-3 p-3 hover:bg-hover focus-visible:-outline-offset-2"
              onClick={() => open(r)}
            >
              <span className="min-w-0 flex-1">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="font-medium break-words min-w-0">{r.title}</span>
                  <StateLabel state={r.state} words={states} />
                  {r.run_id && <span className="text-sm text-accent-text">{t("In progress")}</span>}
                </span>
                <span className="block text-sm text-fg2 break-words mt-1">
                  {whenOf(r)} · {r.schedule.timezone ?? ws.timezone}
                </span>
              </span>
              <ChevronRight size={16} className="text-mute shrink-0" aria-hidden />
            </button>
          ))}
        </div>
      )}
      {ready && review && (
        <Review
          r={review}
          label={label}
          refresh={async () => {
            const fresh = await list.refetch();
            if (!fresh.error)
              open((view) => {
                if (view?.id !== review.id) return view;
                return fresh.data?.find(
                  (r) => r.id === review.id && r.workspace_id === ws.id && r.state !== "removed",
                );
              });
          }}
          close={() => {
            open(undefined);
            void list.refetch();
          }}
        />
      )}
    </section>
  );
}

function Review({
  r,
  label,
  close,
  refresh,
}: {
  r: RoutineRow;
  label: string;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const ws = useWorkspace();
  const names = useNames();
  const [mode, setMode] = useState<"review" | "remove" | "edit">("review");
  const options = {
    quiet: true,
    onSuccess: () => {
      toast(t("Updated routines in {name}", { name: label }));
      close();
    },
  };
  const pause = useAction("routines.pause", options);
  const resume = useAction("routines.resume", options);
  const remove = useAction("routines.remove", options);
  const busy = pause.isPending || resume.isPending || remove.isPending;
  const error = pause.error ?? resume.error ?? remove.error;
  const seen = { id: r.id, expected: r.revision };
  const destination = useReportDestination(r.do);
  const zone = r.schedule.timezone ?? ws.timezone;
  const script = r.check?.script;
  if (mode === "edit")
    return (
      <EditRoutine
        routine={r}
        workspaceLabel={label}
        onClose={() => setMode("review")}
        onSaved={async (_, saved) => {
          if (saved.check?.script) {
            await refresh();
            setMode("review");
          } else options.onSuccess();
        }}
      />
    );
  return (
    <Dialog
      open
      title={mode === "remove" ? t("Remove “{name}”?", { name: r.title }) : r.title}
      about={label}
      onOpenChange={(v) => !v && !busy && close()}
      actions={
        mode === "remove" ? (
          <>
            <Button disabled={busy} onClick={() => setMode("review")}>
              {t("Cancel")}
            </Button>
            <Button kind="danger" busy={remove.isPending} onClick={() => remove.mutate(seen)}>
              {t("Remove")}
            </Button>
          </>
        ) : (
          <>
            <Button kind="ghost" icon={Trash2} disabled={busy} onClick={() => setMode("remove")}>
              {t("Remove")}
            </Button>
            <Button icon={Pencil} disabled={busy} onClick={() => setMode("edit")}>
              {t("Change")}
            </Button>
            {r.state === "paused" && !script && (
              <Button
                kind="primary"
                icon={Play}
                disabled={!destination.ready}
                busy={resume.isPending}
                onClick={() => resume.mutate({ ...seen, hash: r.hash, read: true })}
              >
                {t("Resume")}
              </Button>
            )}
            {(r.state === "active" || r.state === "failing") && (
              <Button kind="primary" icon={Pause} busy={pause.isPending} onClick={() => pause.mutate(seen)}>
                {t("Pause")}
              </Button>
            )}
          </>
        )
      }
    >
      <div className="space-y-3">
        <StateLabel state={r.state} words={states} />
        {r.next_at != null && (
          <p className="text-fg2">
            {t("Next run · {time}", {
              time: new Intl.DateTimeFormat(locale(), {
                dateStyle: "medium",
                timeStyle: "short",
                timeZone: zone,
              }).format(r.next_at),
            })}{" "}
            · {zone}
          </p>
        )}
        {destination.label && (
          <p className="wrap-anywhere">
            {t("Reports in")} · {destination.label}
          </p>
        )}
        <Reads
          lines={r.reads.map((line) => (line.startsWith("It checks MCP connection ") ? said(line) : line))}
        />
        {script && mode === "review" && <CheckScriptReview r={r} refresh={refresh} />}
        <p className="text-fg2">{handsLine(r.hands, names)}</p>
        {mode === "remove" ? (
          <p>{t("It does not run again. What it did stays in the history.")}</p>
        ) : (
          r.state === "paused" && notOwners(r.hands) && <p>{t("Switching it on makes it yours.")}</p>
        )}
        {r.run_id && <p>{t("Changes apply to future runs. The current run continues.")}</p>}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
