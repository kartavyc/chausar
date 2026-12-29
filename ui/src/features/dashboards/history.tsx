import { CalendarClock, Camera, History, Minus, TrendingDown, TrendingUp } from "lucide-react";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Dashboard, Snapshot } from "@/contracts";
import { opQuery, useAction, useEngine, useStatus, useWorkspace, type EngineError } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Load, Segmented, Select, cx } from "@/kit";
import { useCan } from "@/shell/role";
import { readings, readingText, type Reading } from "./readings";

type Figure = { id: string; source: string; title: string; page: string; values: Record<string, unknown> };
function figures(snapshot?: Snapshot): Figure[] {
  if (!Array.isArray(snapshot?.data)) return [];
  return snapshot.data.filter(
    (c): c is Figure =>
      c &&
      typeof c.id === "string" &&
      typeof c.source === "string" &&
      typeof c.title === "string" &&
      typeof c.page === "string" &&
      c.values &&
      typeof c.values === "object",
  );
}
function stamp(s: Snapshot, index: number) {
  const at = new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
    second: "2-digit",
  }).format(s.at);
  return at + " · " + t("Save {n}", { n: index });
}

export function SavedNumbers({
  d,
  close,
  refresh,
  canSave,
}: {
  d: Dashboard;
  close: () => void;
  refresh: () => void;
  canSave: boolean;
}) {
  const online = useStatus().state === "online";
  const can = useCan();
  const [from, chooseFrom] = useState("");
  const [to, chooseTo] = useState("");
  const options = opQuery(useEngine(), useWorkspace().id, "dashboards.snapshots", { id: d.id, figures: [] }, [
    "dashboards",
    "permissions",
  ]);
  const dates = useQuery<Snapshot[], EngineError>({
    ...options,
    enabled: online,
    gcTime: 0,
    refetchOnMount: "always",
  });
  const save = useAction("dashboards.snapshot", {
    quiet: true,
    onSuccess: () => {
      chooseFrom("");
      chooseTo("");
      void dates.refetch();
    },
  });
  const timer = useAction("dashboards.schedule", { quiet: true, onSuccess: refresh });
  const schedule = d.schedule === "weekly" ? "weekly" : d.schedule === "daily" ? "daily" : "off";
  return (
    <Dialog
      open
      title={t("Saved numbers")}
      width="lg"
      onOpenChange={(v) => !v && close()}
      about={t("Compare up to 60 recent saves. Pinned replies and live tables stay out of history.")}
      actions={
        <>
          {canSave && can("dashboards.snapshot") && (
            <Button
              kind="primary"
              icon={Camera}
              busy={save.isPending}
              disabled={!online}
              onClick={() => save.mutate({ id: d.id })}
            >
              {t("Save numbers now")}
            </Button>
          )}
          <Button onClick={close}>{t("Close")}</Button>
        </>
      }
    >
      {(canSave || schedule !== "off") && can("dashboards.schedule") && (
        <div className="mb-4 flex flex-wrap gap-2 items-center rounded-xl bg-wash p-3">
          <CalendarClock size={18} aria-hidden className="text-fg2" />
          <span className="flex-1 min-w-32 font-medium">{t("Save automatically")}</span>
          <Segmented
            label={t("Save automatically")}
            value={schedule}
            options={[
              { value: "off", disabled: timer.isPending || !online, label: t("Off") },
              { value: "daily", disabled: timer.isPending || !online, label: t("Every day") },
              { value: "weekly", disabled: timer.isPending || !online, label: t("Every week") },
            ]}
            onChange={(v) =>
              !timer.isPending && online && timer.mutate({ id: d.id, every: v === "off" ? null : v })
            }
          />
        </div>
      )}
      {timer.error && <ErrorNote error={timer.error} />}
      {save.error && <ErrorNote error={save.error} />}
      {!online ? (
        <p role="status">{t("Reconnect to see saved numbers.")}</p>
      ) : (
        <Load
          query={dates}
          empty={
            <div className="flex flex-col gap-2 items-center text-center py-8">
              <History className="text-mute" size={28} aria-hidden />
              <strong>{t("No numbers saved yet")}</strong>
              {canSave && can("dashboards.snapshot") && (
                <p className="text-fg2">
                  {t("Save a starting point today. The next save will show what changed.")}
                </p>
              )}
            </div>
          }
        >
          {(all) => {
            const later = Math.max(
              0,
              all.findIndex((s) => s.id === to),
            );
            const newer = later < all.length - 1 ? later : 0;
            const i = all.findIndex((s) => s.id === from);
            const older = i > newer ? i : newer + 1;
            const before = all[older],
              after = all[newer];
            if (!after) return null;
            const options = all.map((s, index) => ({ value: s.id, label: stamp(s, all.length - index) }));
            return (
              <>
                {before ? (
                  <div className="grid gap-3 mb-4 sm:grid-cols-2">
                    <Field label={t("Earlier save")}>
                      <Select
                        className="w-full"
                        value={before.id}
                        options={options.slice(newer + 1)}
                        onChange={chooseFrom}
                      />
                    </Field>
                    <Field label={t("Later save")}>
                      <Select
                        className="w-full"
                        value={after.id}
                        options={options.slice(0, -1)}
                        onChange={(v) => {
                          chooseTo(v);
                          chooseFrom(before.id);
                        }}
                      />
                    </Field>
                  </div>
                ) : (
                  <p className="text-sm mb-4">
                    {stamp(after, 1)} · {t("Save again to see changes.")}
                  </p>
                )}
                <ReadPair
                  key={JSON.stringify([before?.id, after.id])}
                  id={d.id}
                  before={before}
                  after={after}
                />
              </>
            );
          }}
        </Load>
      )}
    </Dialog>
  );
}

function ReadPair({ id, before, after }: { id: string; before?: Snapshot; after: Snapshot }) {
  const ids = before ? [before.id, after.id] : [after.id];
  const options = opQuery(useEngine(), useWorkspace().id, "dashboards.snapshots", { id, figures: ids }, [
    "permissions",
  ]);
  const results = useQuery<Snapshot[], EngineError>({ ...options, gcTime: 0 });
  return (
    <Load query={results}>
      {(rows) => {
        const selected = rows.filter((r) => ids.includes(r.id) && Array.isArray(r.data));
        if (selected.length !== ids.length)
          return (
            <p className="text-fg2">
              {t("These figures are unavailable. Reopen history to check the latest saves.")}
            </p>
          );
        return (
          <Comparison
            earlier={figures(selected.find((s) => s.id === before?.id))}
            later={figures(selected.find((s) => s.id === after.id))}
            comparing={!!before}
          />
        );
      }}
    </Load>
  );
}

const identity = (c: Figure) => JSON.stringify([c.id, c.source]);
type Pair = { old?: Reading; now?: Reading };
function align(old: Reading[], now: Reading[]) {
  const pairs = new Map<string, Pair>();
  for (const r of old) pairs.set(r.key, { old: r });
  for (const r of now) pairs.set(r.key, { ...pairs.get(r.key), now: r });
  return Array.from(pairs.values());
}

function Comparison({
  earlier,
  later,
  comparing,
}: {
  earlier: Figure[];
  later: Figure[];
  comparing: boolean;
}) {
  const [more, setMore] = useState(1);
  const [changes, filter] = useState(false);
  const cards = new Map([...earlier, ...later].map((c) => [identity(c), c]));
  const old = new Map(earlier.map((c) => [identity(c), c]));
  const now = new Map(later.map((c) => [identity(c), c]));
  const list = Array.from(cards).flatMap(([id, c]) => {
    const a = old.get(id),
      b = now.get(id);
    const pairs = align(readings(a?.values), readings(b?.values));
    const cut = [a, b].some(
      (d) => d && Array.isArray(d.values.groups) && Number(d.values.groups_total) > d.values.groups.length,
    );
    const visible = changes ? pairs.filter((p) => p.old?.value !== p.now?.value) : pairs;
    if (changes && !visible.length) return [];
    return [{ c, id, visible, cut, renamed: a && b && a.title !== b.title ? a.title : null }];
  });
  let left = more * 40;
  const total = list.reduce((n, r) => n + Math.max(1, r.visible.length), 0);
  return (
    <div>
      {comparing && (
        <div className="flex flex-wrap items-center gap-2 mb-4">
          <p className="min-w-40 flex-1 text-sm text-fg2">
            {t("Only matching sources and units are compared. A dash means no matching figure.")}
          </p>
          <Button
            size="sm"
            aria-pressed={changes}
            kind={changes ? "primary" : "plain"}
            onClick={() => {
              filter(!changes);
              setMore(1);
            }}
          >
            {t("Changes only")}
          </Button>
        </div>
      )}
      {!list.length && (
        <p role="status" className="py-4 text-sm">
          {changes ? t("No changes in comparable numbers.") : t("No saved totals for these cards.")}
        </p>
      )}
      {list.map(({ c, id, visible, cut, renamed }) => {
        if (left <= 0) return null;
        const page = visible.slice(0, left);
        left -= Math.max(1, page.length);
        return (
          <section key={id} className="mb-3 rounded-xl border border-line">
            <div className="bg-wash rounded-t-xl px-3 py-2 flex items-center gap-2 flex-wrap">
              <h3 className="font-semibold break-words min-w-0">{t(c.title)}</h3>
              <span className="text-xs text-fg2">{t(c.page)}</span>
              {renamed && (
                <span className="text-xs text-fg2">{t("Previously {name}", { name: t(renamed) })}</span>
              )}
            </div>
            {cut && (
              <p className="text-sm text-fg2 px-3 py-1">
                {t("Only part of the groups were saved. Totals cover all records.")}
              </p>
            )}
            {!page.length && <p className="p-3 text-sm text-fg2">{t("No saved totals for these cards.")}</p>}
            {page.map(({ old, now }) => {
              const r = now ?? old!;
              const diff = now && old ? now.value - old.value : undefined;
              const Icon = diff === 0 ? Minus : diff && diff > 0 ? TrendingUp : TrendingDown;
              return (
                <div
                  key={r.key}
                  className="grid grid-cols-3 gap-2 px-3 py-3 border-t border-line items-center sm:grid-cols-[1.3fr_repeat(3,1fr)]"
                >
                  <div className="col-span-full sm:col-span-1 break-words text-sm">{r.label}</div>
                  {comparing && <Amount label={t("Earlier")} value={old && readingText(old)} />}
                  <Amount label={comparing ? t("Later") : t("Saved")} value={now && readingText(now)} />
                  {comparing && (
                    <Amount
                      label={t("Change in value")}
                      value={
                        diff !== undefined && Math.abs(diff) <= Number.MAX_SAFE_INTEGER
                          ? (diff > 0 ? "+" : "") + readingText({ value: diff, currency: r.currency })
                          : undefined
                      }
                      icon={Icon}
                    />
                  )}
                </div>
              );
            })}
          </section>
        );
      })}
      {total > 40 * more && <Button onClick={() => setMore((m) => m + 1)}>{t("Show more figures")}</Button>}
    </div>
  );
}

function Amount({ label, value, icon: Icon }: { label: string; value?: string; icon?: typeof Minus }) {
  return (
    <div className="min-w-0">
      <div className="text-xs text-mute">{label}</div>
      <div className={cx("nums font-medium [overflow-wrap:anywhere]", Icon && value && "text-accent-text")}>
        {Icon && value && <Icon className="inline mr-1" aria-hidden size={14} />}
        {value ?? "—"}
      </div>
    </div>
  );
}
