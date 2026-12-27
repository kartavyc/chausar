import { X } from "lucide-react";
import type { Insight } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { said } from "@/i18n/said";
import { t } from "@/i18n";
import { Button, IconButton, List, Popover, Section, full, money, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { useCan, useOwner } from "@/shell/role";
import { type Place, recordPlace } from "./places";

/** Steps that only look at something: they open it instead of running anything. */
const opens = (i: Insight): Place | null => {
  const s = i.suggestion;
  if (!s) return null;
  const input = (s.input ?? {}) as Record<string, unknown>;
  const id = typeof input.id === "string" ? input.id : "";
  switch (s.op) {
    case "objects.get":
    case "approvals.get":
    case "tasks.get":
      return recordPlace(id);
    case "workspaces.list":
      return { to: "/settings/workspace" };
    case "money.summary":
      return { to: "/money" };
    case "objects.query":
      return {
        to:
          input.type === "customer"
            ? "/customers"
            : input.type === "expense"
              ? "/money?view=expense"
              : "/money",
      };
    default:
      return null;
  }
};
const open = (p: Place) => (p.panel !== undefined ? openPanel(p.panel, p.id) : go(p.to));

/**
 * Up to three findings. Interrupted actions need review even when another
 * Home update already mentions the same source.
 */
export function Next({ updated }: { updated: Set<string> }) {
  const found = useOp("insights.list", { states: ["open", "review"], limit: 3 }, { topics: ["insights"] });
  const items = found.data
    ?.slice(0, 3)
    .filter((i) => i.state === "review" || !i.evidence.some((id) => updated.has(id)));
  if (!items?.length) return null;
  return (
    <Section title={t("Worth doing next")}>
      {!items.some((i) => i.state === "review") && (
        <p className="text-sm text-mute">{t("Most serious first, then the most money at stake")}</p>
      )}
      <List>
        {items.map((i) => (
          <Step key={i.id} i={i} />
        ))}
      </List>
    </Section>
  );
}

function Step({ i }: { i: Insight }) {
  const act = useAction("insights.act", { onSuccess: () => toast(t("Done")) });
  const dismiss = useAction("insights.dismiss");
  const can = useCan();
  const place = opens(i);
  // A watched thing that changed can be told to stop from where it speaks.
  const watch = ["watch_change", "stock_returned"].includes(i.kind)
    ? i.evidence.find((e) => e.startsWith("wch_"))
    : undefined;
  const stop = useAction("watches.remove", { onSuccess: () => toast(t("No longer watched.")) });
  return (
    <li className="flex flex-col gap-2 py-3">
      <div className="flex items-baseline justify-between gap-3">
        <p className="font-medium">{said(i.title)}</p>
        {i.worth && <span className="nums shrink-0 text-sm text-mute">{money(i.worth)}</span>}
      </div>
      <p className="whitespace-pre-line text-sm text-fg2">{said(i.body)}</p>
      {i.state === "review" ? (
        <>
          <CheckStep i={i} />
          <Evidence ids={i.evidence} />
        </>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          {i.suggestion && place ? (
            <Button size="sm" onClick={() => open(place)}>
              {said(i.suggestion.title)}
            </Button>
          ) : (
            i.suggestion &&
            can("insights.act") && (
              <Button size="sm" busy={act.isPending} onClick={() => act.mutate({ id: i.id })}>
                {said(i.suggestion.title)}
              </Button>
            )
          )}
          <Evidence ids={i.evidence} />
          {watch && can("watches.remove") && (
            <Button size="sm" kind="ghost" busy={stop.isPending} onClick={() => stop.mutate({ id: watch })}>
              {t("Stop watching")}
            </Button>
          )}
          {can("insights.dismiss") && (
            <IconButton
              size="sm"
              icon={X}
              label={t("Not now")}
              onClick={() => dismiss.mutate({ id: i.id })}
            />
          )}
        </div>
      )}
    </li>
  );
}

/** The owner records what they found. Neither answer invokes the suggestion. */
export function CheckStep({ i, close }: { i: Insight; close?: () => void }) {
  const owner = useOwner();
  const can = useCan();
  const resolve = useAction("insights.resolve");
  const dismiss = useAction("insights.dismiss");
  const busy = resolve.isPending || dismiss.isPending;
  const result = i.result as {
    error?: unknown;
    recovery?: unknown;
    attempt?: { started_at?: unknown };
  } | null;
  const started = result?.attempt?.started_at;
  return (
    <div className="space-y-2 rounded-lg bg-wait-soft p-3 text-sm">
      {i.suggestion && <p className="font-medium">{said(i.suggestion.title)}</p>}
      {typeof started === "number" && Number.isFinite(new Date(started).getTime()) && (
        <p className="text-fg2">
          {t("Started at")} · {full(started)}
        </p>
      )}
      <p>
        {typeof result?.error === "string" ? said(result.error) : t("Check what happened")}{" "}
        {typeof result?.recovery === "string" && said(result.recovery)}
      </p>
      <div className="flex flex-wrap gap-2">
        {can("activity.list") && (
          <Button
            size="sm"
            onClick={() => {
              close?.();
              go("/activity");
            }}
          >
            {t("Activity")}
          </Button>
        )}
        {owner && (
          <>
            <Button size="sm" disabled={busy} onClick={() => resolve.mutate({ id: i.id })}>
              {t("Mark as done")}
            </Button>
            <Button size="sm" disabled={busy} onClick={() => dismiss.mutate({ id: i.id })}>
              {t("Dismiss")}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

/** What an insight rests on: the records it was found in, each opening where it lives. */
export function Evidence({ ids, onOpen }: { ids: string[]; onOpen?: () => void }) {
  if (!ids.length) return null;
  return (
    <Popover
      label={t("What this rests on")}
      trigger={
        <Button size="sm" kind="ghost">
          {t("What this rests on")}
        </Button>
      }
    >
      <ul className="flex flex-col gap-1 p-2">
        {ids.slice(0, 8).map((id) => (
          <li key={id}>
            <Source id={id} onOpen={onOpen} />
          </li>
        ))}
      </ul>
    </Popover>
  );
}

const kind = (panel: string) =>
  panel === "approval"
    ? t("A request waiting for your answer")
    : panel === "task"
      ? t("A task")
      : panel === "run"
        ? t("Work an agent is doing")
        : t("A record");

function Source({ id, onOpen }: { id: string; onOpen?: () => void }) {
  const place = recordPlace(id);
  const isRecord = place.panel === "record" || place.panel === "invoice" || place.panel === "customer";
  const o = useOp("objects.get", { id }, { enabled: isRecord });
  const label = isRecord
    ? (o.data?.title ?? t("A record"))
    : place.panel
      ? kind(place.panel)
      : place.to === "/inbox"
        ? t("A conversation")
        : place.to === "/settings/watching"
          ? t("Something you watch")
          : t("A record");
  return (
    <button
      type="button"
      className="w-full rounded-sm px-2 py-1 text-left hover:bg-hover"
      onClick={() => {
        onOpen?.();
        open(place);
      }}
    >
      {label}
    </button>
  );
}
