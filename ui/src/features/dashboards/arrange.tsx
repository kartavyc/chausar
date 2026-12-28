import { hasReports, reportOf } from "./report-data";
import {
  ArrowLeft,
  ArrowRight,
  ChartColumn,
  FileText,
  Grid2X2,
  Plus,
  Table2,
  Trash2,
  Undo2,
} from "lucide-react";
import { useRef, useState } from "react";
import type { Dashboard, Widget } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, Select, Textarea, confirm, cx } from "@/kit";
import { useMay } from "@/shell/role";
import { useNarrow } from "@/shell/layout";
import { go } from "@/shell/router";
import { type Draft, addCard, movePage, reorder, setCard, start, toPage } from "./layout";
import { ChartFields, chartDraft } from "./chart-editor";

type Edit = (draft: Draft, field?: string) => void;
const label = (name: string) => (name.trim() ? t(name) : t("Untitled"));
const note = (w: Widget) => (typeof w.options?.text === "string" ? w.options.text : "");

export function Arrange({ open }: { open: () => void }) {
  const narrow = useNarrow();
  const may = useMay("dashboards.save");
  if (!may) return null;
  return narrow ? (
    <IconButton icon={Grid2X2} label={t("Arrange")} onClick={open} />
  ) : (
    <Button icon={Grid2X2} size="sm" onClick={open}>
      {t("Arrange")}
    </Button>
  );
}

export function ArrangeEditor({
  base,
  current,
  initial,
  card,
  close,
  saved,
}: {
  base: Dashboard;
  current: Dashboard;
  initial?: string;
  card?: string;
  close: () => void;
  saved: (page: string) => void;
}) {
  const [history, set] = useState<{ draft: Draft; past: Draft[]; field?: string }>(() => ({
    draft: start(base, initial, card),
    past: [],
  }));
  const { draft: s, past } = history;
  const page = s.pages[s.page]!;
  const cards = page.widgets ?? [];
  const active = cards[s.card];
  const report = reportOf(page);
  const save = useAction("dashboards.save", { quiet: true });
  const changed = base.version !== current.version || save.error?.code === "conflict";
  const update: Edit = (draft, field) => {
    if (draft === s) return;
    set({ draft, past: field && history.field === field ? past : [...past.slice(-39), s], field });
  };
  const select = (page: number, card = 0) => set({ past, draft: { ...s, page, card } });
  const pageName = (name: string) =>
    update({ ...s, pages: s.pages.map((p, i) => (i === s.page ? { ...p, title: name } : p)) }, "page");
  const addPage = () =>
    update({
      ...s,
      pages: [
        ...s.pages,
        { id: crypto.randomUUID(), title: t("Page {n}", { n: s.pages.length + 1 }), widgets: [] },
      ],
      page: s.pages.length,
      card: 0,
    });
  const removePage = () =>
    update({ ...s, pages: s.pages.filter((_, i) => i !== s.page), page: Math.max(0, s.page - 1), card: 0 });
  const createNote = () =>
    update(
      addCard(s, {
        id: crypto.randomUUID(),
        kind: "text",
        title: t("Next steps"),
        layout: { x: 0, y: 0, w: 12, h: 2 },
        options: { text: "" },
      }),
    );
  const createChart = () =>
    update(
      addCard(s, {
        id: crypto.randomUUID(),
        kind: "chart",
        title: t("Chart"),
        layout: { x: 0, y: 0, w: 6, h: 5 },
        options: { chart: "bar", csv: "" },
      }),
    );
  const title = s.title.trim();
  const invalidPage = s.pages.find((p) => !p.title.trim() || p.widgets?.some((w) => !w.title.trim()));
  const invalidChart = s.pages.find((p) => p.widgets?.some((w) => w.kind === "chart" && !chartDraft(w)));
  const restricted = !!(base.restricted || current.restricted);
  const cannotCopy = changed && (hasReports(base) || restricted);
  const why = cannotCopy
    ? restricted
      ? t("This dashboard is limited to named reviewers.")
      : t("Report pages cannot be copied here.")
    : !past.length
      ? t("Make a change first")
      : !title || new TextEncoder().encode(title).length > 200
        ? t("Use a shorter, nonempty dashboard name.")
        : invalidPage
          ? t("Check the page and card names on {page}.", { page: label(invalidPage.title) })
          : invalidChart
            ? t("Check the chart data on {page}.", { page: label(invalidChart.title) })
            : undefined;
  const commit = () => {
    if (save.isPending || why) return;
    save.mutate(
      {
        ...(!changed && { id: base.id, version: base.version }),
        title,
        pages: s.pages,
        note: t("Arranged dashboard"),
      },
      {
        onSuccess: (d) => {
          close();
          const id = d.pages[s.page]?.id ?? "";
          if (changed) go("/dashboards/" + encodeURIComponent(d.id) + "?page=" + encodeURIComponent(id));
          else saved(id);
        },
      },
    );
  };
  const dismiss = async () => {
    if (save.isPending) return;
    if (
      !past.length ||
      (await confirm({
        title: t("Discard layout changes?"),
        about: t("The saved dashboard will stay as it is."),
        action: t("Discard changes"),
      }))
    )
      close();
  };
  const choices = s.pages.map((p, i) => ({ value: String(i), label: label(p.title) }));
  return (
    <Dialog
      open
      width="lg"
      title={t("Arrange dashboard")}
      onOpenChange={(v) => {
        if (!v) void dismiss();
      }}
      actions={
        <>
          <Button
            kind="ghost"
            size="sm"
            icon={Undo2}
            disabled={!past.length || save.isPending}
            onClick={() => set({ past: past.slice(0, -1), draft: past[past.length - 1]! })}
          >
            {t("Undo")}
          </Button>
          <Button size="sm" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" size="sm" why={why} busy={save.isPending} onClick={commit}>
            {changed ? t("Save as a copy") : t("Save changes")}
          </Button>
        </>
      }
    >
      <fieldset disabled={save.isPending} className="flex min-w-0 flex-col gap-3 text-sm">
        {changed && (
          <p role="alert" className="rounded-md bg-inner p-3">
            {restricted
              ? t(
                  "Another edit was saved. Reopen the dashboard to make changes with the current reviewer access.",
                )
              : cannotCopy
                ? t(
                    "Another edit was saved. Close this editor and reopen the dashboard before rearranging reports.",
                  )
                : t(
                    "Another edit was saved. Your draft is still here. Save a separate dashboard in this workspace to keep both. Comments, alerts and shared links stay with the original.",
                  )}
          </p>
        )}
        {save.error && save.error.code !== "conflict" && <ErrorNote error={save.error} />}
        <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
          <Field label={t("Dashboard name")}>
            <Input value={s.title} onChange={(e) => update({ ...s, title: e.target.value }, "title")} />
          </Field>
          <Field label={t("Page name")}>
            <Input disabled={!!report} value={page.title} onChange={(e) => pageName(e.target.value)} />
          </Field>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Select
            className="max-w-44"
            label={t("Page to arrange")}
            value={String(s.page)}
            options={choices}
            onChange={(v) => select(Number(v))}
          />
          {s.pages.length > 1 && (
            <>
              <IconButton
                size="sm"
                label={t("Move page earlier")}
                icon={ArrowLeft}
                disabled={s.page === 0}
                onClick={() => update(movePage(s, s.page - 1))}
              />
              <IconButton
                size="sm"
                label={t("Move page later")}
                icon={ArrowRight}
                disabled={s.page === s.pages.length - 1}
                onClick={() => update(movePage(s, s.page + 1))}
              />
              {!cards.length && (
                <IconButton size="sm" label={t("Remove empty page")} icon={Trash2} onClick={removePage} />
              )}
            </>
          )}
          <Button size="sm" icon={Plus} disabled={s.pages.length >= 20} onClick={addPage}>
            {t("Add page")}
          </Button>
          <Button size="sm" icon={FileText} disabled={!!report || cards.length >= 40} onClick={createNote}>
            {t("Add note")}
          </Button>
          <Button
            size="sm"
            icon={ChartColumn}
            disabled={!!report || cards.length >= 40}
            onClick={createChart}
          >
            {t("Add chart")}
          </Button>
        </div>
        {report ? (
          <p className="rounded-lg bg-inner p-3 text-sm">
            {t(
              "You can move this page here. To change its title or text, open the page and choose Edit report.",
            )}
          </p>
        ) : (
          <div className="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] items-start gap-4 narrow:grid-cols-1">
            <div className="min-w-0">
              <LayoutMap
                cards={cards}
                selected={s.card}
                select={(i) => select(s.page, i)}
                move={(i, j) => update(reorder(s, i, j))}
              />
              <p className="mt-2 text-xs text-mute">
                {cards.length === 1
                  ? t("Adjust the card size or add another card.")
                  : cards.length
                    ? t(
                        "Choose a card to edit. Drag cards or use the arrows to reorder. Phones show cards in this order.",
                      )
                    : t("Add a chart or note, or move a card here from another page.")}
              </p>
            </div>
            {active && <Inspector key={active.id} s={s} w={active} update={update} choices={choices} />}
          </div>
        )}
      </fieldset>
    </Dialog>
  );
}

function LayoutMap({
  cards,
  selected,
  select,
  move,
}: {
  cards: Widget[];
  selected: number;
  select: (i: number) => void;
  move: (i: number, j: number) => void;
}) {
  const dragged = useRef<number | null>(null);
  const [over, mark] = useState<number>();
  return (
    <div
      className="grid max-h-72 min-h-20 grid-cols-12 content-start gap-1.5 overflow-auto rounded-lg border border-line bg-inner p-2 [grid-auto-rows:1.5rem] narrow:max-h-48"
      role="group"
      aria-label={t("Layout preview")}
    >
      {cards.map((w, i) => {
        const l = w.layout ?? { x: 0, y: i * 3, w: 12, h: 3 };
        const Icon =
          w.kind === "text" ? FileText : w.kind === "records" || w.kind === "table" ? Table2 : ChartColumn;
        return (
          <button
            type="button"
            key={w.id}
            draggable
            title={label(w.title)}
            aria-pressed={i === selected}
            aria-label={label(w.title)}
            onClick={() => select(i)}
            onDragStart={(e) => {
              dragged.current = i;
              e.dataTransfer.setData("application/x-chausar-card", String(i));
              e.dataTransfer.effectAllowed = "move";
            }}
            onDragOver={(e) => {
              if (dragged.current !== null) {
                e.preventDefault();
                mark(i);
              }
            }}
            onDrop={(e) => {
              e.preventDefault();
              if (dragged.current !== null) move(dragged.current, i);
              dragged.current = null;
              mark(undefined);
            }}
            onDragEnd={() => {
              dragged.current = null;
              mark(undefined);
            }}
            style={{ gridColumn: l.x + 1 + " / span " + l.w, gridRow: l.y + 1 + " / span " + l.h }}
            className={cx(
              "flex min-w-0 cursor-grab flex-col items-start gap-1 overflow-hidden rounded-md border p-2 text-left text-xs active:cursor-grabbing",
              i === selected
                ? "border-accent bg-accent-soft text-accent-text"
                : "border-line bg-surface text-fg hover:border-field",
              over === i && "ring-2 ring-focus",
            )}
          >
            <span className="flex w-full min-w-0 items-center gap-1">
              <Icon aria-hidden size={13} className="shrink-0" />
              <span className="truncate font-medium">{label(w.title)}</span>
            </span>
            {w.kind === "text" && <span className="line-clamp-3 wrap-anywhere">{note(w)}</span>}
          </button>
        );
      })}
    </div>
  );
}

function Inspector({
  s,
  w,
  update,
  choices,
}: {
  s: Draft;
  w: Widget;
  update: Edit;
  choices: { label: string; value: string }[];
}) {
  const cards = s.pages[s.page]?.widgets ?? [];
  const l = w.layout ?? { x: 0, y: 0, w: 6, h: 3 };
  const widths = new Map<number, string>([
    [3, t("Quarter")],
    [4, t("Third")],
    [6, t("Half")],
    [8, t("Two thirds")],
    [9, t("Three quarters")],
    [12, t("Full width")],
  ]);
  if (!widths.has(l.w)) widths.set(l.w, l.w + "/12");
  const heights = new Map<number, string>([
    [2, t("Short")],
    [3, t("Medium")],
    [4, t("Tall")],
    [5, t("Extra tall")],
    [7, t("Largest")],
  ]);
  if (!heights.has(l.h)) heights.set(l.h, t("{n} rows", { n: l.h }));
  const options = (m: Map<number, string>) =>
    [...m].map(([value, label]) => ({ value: String(value), label }));
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-center gap-2">
        <span className="mr-auto text-fg2" aria-live="polite">
          {t("Card {n} of {count}", { n: s.card + 1, count: cards.length })}
        </span>
        <IconButton
          size="sm"
          label={t("Move card earlier")}
          icon={ArrowLeft}
          disabled={s.card === 0}
          onClick={() => update(reorder(s, s.card, s.card - 1))}
        />
        <IconButton
          size="sm"
          label={t("Move card later")}
          icon={ArrowRight}
          disabled={s.card === cards.length - 1}
          onClick={() => update(reorder(s, s.card, s.card + 1))}
        />
      </div>
      <Field label={t("Card title")}>
        <Input value={w.title} onChange={(e) => update(setCard(s, { title: e.target.value }), "card")} />
      </Field>
      <div className="grid grid-cols-2 gap-2">
        <Field label={t("Width")}>
          <Select
            value={String(l.w)}
            options={options(widths)}
            onChange={(v) => update(setCard(s, { layout: { ...l, w: Number(v) } }))}
          />
        </Field>
        <Field label={t("Height")}>
          <Select
            value={String(l.h)}
            options={options(heights)}
            onChange={(v) => update(setCard(s, { layout: { ...l, h: Number(v) } }))}
          />
        </Field>
      </div>
      {w.kind === "text" && (
        <>
          <Field label={t("Note text")}>
            <Textarea
              rows={3}
              value={note(w)}
              onChange={(e) =>
                update(setCard(s, { options: { ...w.options, text: e.target.value } }), "note")
              }
            />
          </Field>
          <p className="text-xs text-mute">
            {t("Notes can appear in shared snapshots and reports. Leave out private details.")}
          </p>
        </>
      )}
      {w.kind === "chart" && (
        <ChartFields
          w={w}
          change={(options, field) => update(setCard(s, { options }), field && `${w.id}:${field}`)}
        />
      )}
      {choices.length > 1 && (
        <Field label={t("Move to page")}>
          <Select
            value={String(s.page)}
            options={choices.map((c, i) => ({
              ...c,
              disabled: !!reportOf(s.pages[i]) || (s.pages[i]?.widgets?.length ?? 0) >= 40,
            }))}
            onChange={(v) => update(toPage(s, Number(v)))}
          />
        </Field>
      )}
    </div>
  );
}
