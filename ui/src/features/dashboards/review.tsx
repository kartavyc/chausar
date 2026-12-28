import { cardPage, reportOf } from "./report-data";
import { useEffect, useRef, useState } from "react";
import type { Comment, Dashboard, PageRoutineList, RevisionBrief, RevisionScope } from "@/contracts";
import { asError, type EngineError, useCall, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Select, Textarea } from "@/kit";
import { Preview } from "./review-preview";
import { originFor } from "./revision-request";
import { useCan } from "@/shell/role";
import {
  type Edit,
  type Selection,
  before,
  readEdits,
  reviewPrompt,
  reviewSchema,
  revise,
  selection,
  stillCurrent,
} from "./revision";

export function useReview() {
  const can = useCan();
  return useHas("agents.ask") && can("agents.ask") && can("dashboards.save") && can("dashboards.comments");
}

type Props = {
  d: Dashboard;
  initial?: string;
  widget?: string;
  /** Answer this open comment with a draft. The dashboard itself is not saved. */
  from?: Comment;
  /** Present only when asking the maker for a durable draft. */
  origins?: PageRoutineList[];
  close: () => void;
  saved: () => void;
};
type Step = "choose" | "check" | "compare";

function toggled<T>(old: Set<T>, id: T, on: boolean) {
  const next = new Set(old);
  if (on) next.add(id);
  else next.delete(id);
  return next;
}

export function ReviewBoard({ d, initial, widget: about, from: comment, origins, close, saved }: Props) {
  // Keep a snapshot of everything the person approved sharing. A changing
  // query must never put different content behind the same checkboxes.
  const [base] = useState(d);
  const [from] = useState(comment);
  const widget = from?.widget_id ?? about;
  const prior = origins && from?.request?.scope;
  const retry = prior && prior.version === base.version && prior.stamp === from?.stamp ? prior : undefined;
  const [index, show] = useState(() => {
    if (origins) {
      const eligible = (p: Dashboard["pages"][number]) =>
        originFor(p, origins) && (!widget || p.widgets?.some((w) => w.id === widget));
      const last = base.pages.findIndex((p) => p.id === retry?.page && eligible(p));
      const first = base.pages.findIndex(eligible);
      if (first >= 0) return last >= 0 ? last : first;
    }
    const requested = base.pages.findIndex(
      (p) => cardPage(p) && (widget ? p.widgets?.some((w) => w.id === widget) : p.id === initial),
    );
    return requested >= 0 ? requested : base.pages.findIndex(cardPage);
  });
  const page = base.pages[index];
  const again = retry && retry.page === page?.id ? retry : undefined;
  const [ids, select] = useState(() => new Set<string>(again?.cards ?? (widget ? [widget] : [])));
  const [chosen, include] = useState<Comment[]>(from ? [from] : []);
  const [notes, share] = useState(again?.notes ?? false);
  const [request, write] = useState(again?.request ?? "");
  const [reviewed, keep] = useState<{ scope: RevisionScope; brief: RevisionBrief; chat: string }>();
  const [step, go] = useState<Step>("choose");
  const [edits, propose] = useState<Edit[]>([]);
  const [accepted, accept] = useState(new Set<Edit>());
  const [noteId] = useState(() => crypto.randomUUID());
  const [busy, working] = useState(false);
  const [error, fail] = useState<EngineError>();
  const [problem, warn] = useState("");
  const [obsolete, invalidate] = useState(false);
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  const all = useOp("dashboards.comments", { id: base.id }, { topics: ["dashboards", "dashboard_comments"] });
  if (!page) return null;
  const cards = page.widgets ?? [];
  const shown = (all.data ?? []).filter(
    (c) =>
      !from &&
      c.state === "open" &&
      (widget ? c.widget_id === widget : !c.widget_id || cards.some((w) => w.id === c.widget_id)),
  );
  const scope = selection(page, ids, chosen, notes, request);
  const input = JSON.stringify(scope.context);
  const changes = edits.filter((e) => accepted.has(e));
  const updated = revise(page, scope, changes, { id: noteId, title: t("Next steps") });
  const relocated = cards.filter((w, i) => {
    const to = updated.widgets?.[i]?.layout;
    return to?.x !== w.layout?.x || to?.y !== w.layout?.y;
  });
  const origin = origins && originFor(page, origins);
  const latest = all.data?.find((c) => c.id === from?.id);
  const stale =
    obsolete ||
    !stillCurrent(base, d, chosen, all.data ?? []) ||
    !!(
      from &&
      (latest?.draft || latest?.request?.id !== from.request?.id || latest?.request?.state === "working")
    ) ||
    !!(
      origins &&
      (!origin ||
        all.error ||
        (reviewed &&
          (reviewed.chat !== origin.conversation_id || reviewed.brief.agent_id !== origin.agent_id)))
    );
  const tooLong = !origins && input.length > 12000;
  const canAsk = !!(request.trim() || chosen.length) && !tooLong && (scope.canAdd || scope.cards.length > 0);
  const back = () => {
    fail(undefined);
    warn("");
    keep(undefined);
    go("choose");
  };

  async function run() {
    if (stale || pending.current || !canAsk) return;
    const save = step === "compare";
    if (save && !changes.length) return;
    const controller = new AbortController();
    const signal = controller.signal;
    pending.current = controller;
    working(true);
    fail(undefined);
    warn("");
    const current = async () => {
      const [board, list] = await Promise.all([
        call("dashboards.get", { id: base.id }, signal),
        call("dashboards.comments", { id: base.id }, signal),
      ]);
      if (signal.aborted) return false;
      const subject = from && list.find((c) => c.id === from.id);
      if (
        stillCurrent(base, board, chosen, list) &&
        !subject?.draft &&
        subject?.request?.id === from?.request?.id
      )
        return true;
      invalidate(true);
      return false;
    };
    try {
      if (origins) {
        if (!from || !origin || !page?.id) return;
        if (step === "choose") {
          const chosenScope: RevisionScope = {
            id: base.id,
            version: base.version,
            comment: from.id,
            stamp: from.stamp,
            page: page.id,
            cards: scope.cards.map((w) => w.id!),
            notes,
            request,
          };
          const brief = await call("dashboards.revision_brief", chosenScope, signal);
          if (signal.aborted) return;
          keep({ scope: chosenScope, brief, chat: origin.conversation_id });
          go("check");
        } else if (reviewed) {
          await call(
            "dashboards.revision_ask",
            {
              scope: reviewed.scope,
              content: reviewed.brief.content,
              after: from.request?.id ?? null,
            },
            signal,
          );
          if (!signal.aborted) saved();
        }
        return;
      }
      if (!(await current())) return;
      if (save) {
        const change = {
          id: base.id,
          version: base.version,
          pages: base.pages.map((p, i) => (i === index ? updated : p)),
        };
        if (from)
          await call("dashboards.revision_draft", { ...change, comment: from.id, stamp: from.stamp }, signal);
        else
          await call(
            "dashboards.save",
            { ...change, title: base.title, note: t("Applied reviewed edits") },
            signal,
          );
        if (!signal.aborted) saved();
        return;
      }
      // No key or existing conversation. Closing this ask cancels the wait
      // and avoids a detached background job. Never pass tools or record IDs.
      const reply = await call(
        "agents.ask",
        {
          title: t("Suggest dashboard edits"),
          prompt: reviewPrompt,
          context: scope.context,
          tools: [],
          output_schema: reviewSchema,
        },
        signal,
      );
      if (signal.aborted || !(await current())) return;
      const suggestions = readEdits(reply.data, scope);
      if (!suggestions?.length) {
        warn(
          suggestions
            ? t("No changes suggested. Try a more specific request.")
            : t("The suggestions could not be checked. Your draft is still here."),
        );
        return;
      }
      propose(suggestions);
      accept(new Set());
      go("compare");
    } catch (e) {
      if (!signal.aborted) {
        const problem = asError(e);
        fail(problem);
        if (origins && step === "check") {
          keep(undefined);
          go("choose");
          void all.refetch();
        }
      }
    } finally {
      pending.current = null;
      if (!signal.aborted) working(false);
    }
  }

  const submitting = busy && (step === "compare" || (!!origins && step === "check"));
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => {
        if (!o && !submitting) close();
      }}
      title={
        step === "choose"
          ? origins
            ? t("Ask the original agent")
            : from
              ? t("Draft a revision")
              : t("Suggest edits")
          : step === "check"
            ? t("Review request")
            : t("Compare changes")
      }
      about={t("Page {page} · Version {n}", { page: t(page.title), n: base.version })}
      actions={
        <>
          <Button onClick={close} disabled={submitting}>
            {t("Close")}
          </Button>
          {step !== "choose" && (
            <Button disabled={busy} onClick={back}>
              {t("Edit request")}
            </Button>
          )}
          {step === "choose" ? (
            <Button
              kind="primary"
              busy={busy}
              onClick={() => (origins ? void run() : go("check"))}
              disabled={stale || !canAsk}
            >
              {t("Review request")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              onClick={() => void run()}
              disabled={stale || !canAsk || (step === "compare" && !changes.length)}
            >
              {step === "check"
                ? origins
                  ? t("Request draft")
                  : t("Ask AI")
                : from
                  ? t("Save draft ({n})", { n: changes.length })
                  : t("Apply selected ({n})", { n: changes.length })}
            </Button>
          )}
        </>
      }
    >
      <div key={step} inert={busy && step === "choose"} className="space-y-4 wrap-anywhere">
        {stale && (
          <p role="alert" className="text-danger">
            {t(
              "The dashboard or a selected comment changed. Copy your request and reopen the latest dashboard.",
            )}
          </p>
        )}
        {all.error && <ErrorNote error={all.error} />}
        {step === "choose" && (
          <>
            {from && (
              <div className="space-y-1 rounded-lg bg-wash p-3">
                <p className="text-xs text-mute">{t("Comment to answer")}</p>
                <p className="whitespace-pre-wrap">{from.text}</p>
              </div>
            )}
            {!widget && base.pages.length > 1 && (
              <Field label={t("Page")}>
                <Select
                  value={String(index)}
                  options={base.pages.map((p, i) => ({
                    value: String(i),
                    label: t(p.title),
                    disabled: origins ? !originFor(p, origins) : !!reportOf(p),
                  }))}
                  onChange={(value) => {
                    show(Number(value));
                    select(new Set());
                    include(from ? [from] : []);
                    share(false);
                  }}
                />
              </Field>
            )}
            <Field label={t("What should change?")}>
              <Textarea
                rows={2}
                maxLength={2000}
                value={request}
                onChange={(e) => write(e.target.value)}
                placeholder={t("For example, make the headline clearer and suggest next steps.")}
              />
            </Field>
            <div className="space-y-2">
              <p className="font-medium">{t("Cards the AI may edit")}</p>
              <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
                {cards.map(
                  (w, i) =>
                    w.id && (
                      <div key={w.id} className="rounded-lg border border-line p-3">
                        <Checkbox
                          checked={ids.has(w.id)}
                          onChange={(on) => select(toggled(ids, w.id!, on))}
                          label={
                            cards.some((other) => other !== w && other.title === w.title)
                              ? t("Card {n}", { n: i + 1 }) + " · " + t(w.title)
                              : t(w.title) || t("Card {n}", { n: i + 1 })
                          }
                        />
                      </div>
                    ),
                )}
              </div>
              {scope.cards.some((w) => w.kind === "text") && (
                <Checkbox checked={notes} label={t("Include text from selected notes")} onChange={share} />
              )}
              {!scope.cards.length && (
                <p className="text-sm text-mute">
                  {scope.canAdd
                    ? t("With no cards selected, the AI can only suggest a new note.")
                    : t("This page is full. Choose a card to edit.")}
                </p>
              )}
            </div>
            {!!shown.length && (
              <div className="space-y-2">
                <p className="font-medium">{t("Comments to share")}</p>
                {shown.map((c) => (
                  <div key={c.id} className="space-y-1 rounded-lg bg-wash p-3">
                    <Checkbox
                      checked={chosen.some((m) => m.id === c.id)}
                      label={c.text}
                      onChange={(on) => include(on ? [...chosen, c] : chosen.filter((m) => m.id !== c.id))}
                    />
                    <p className="text-xs text-mute pl-6">
                      {t(cards.find((w) => w.id === c.widget_id)?.title ?? "Dashboard")}
                    </p>
                  </div>
                ))}
              </div>
            )}
            {!request.trim() && !chosen.length && (
              <p className="text-sm text-mute">{t("Write a request or select a comment to continue.")}</p>
            )}
            {tooLong && <p role="alert">{t("Too much text. Choose fewer items or shorten the request.")}</p>}
          </>
        )}
        {step === "check" && <Preview scope={scope} reviewed={reviewed} />}
        {step === "compare" && (
          <>
            <p>
              {from
                ? t(
                    "Only checked changes go into the draft. The dashboard stays as it is until you publish the draft.",
                  )
                : t("Only checked changes will be saved. Check the wording and any numbers before applying.")}
            </p>
            {edits.map((e) => (
              <Change
                key={e.card + e.field}
                scope={scope}
                edit={e}
                checked={accepted.has(e)}
                disabled={busy || stale}
                onChange={(on) => accept(toggled(accepted, e, on))}
              />
            ))}
            {!!relocated.length && (
              <p className="text-sm text-fg2">
                {t("Also moves these cards to fit: {cards}", {
                  cards: relocated.map((w) => t(w.title)).join(", "),
                })}
              </p>
            )}
            {base.published && !from && (
              <p className="text-sm text-fg2">
                {t("This dashboard is published. Its viewers may see saved changes.")}
              </p>
            )}
          </>
        )}
        {error && <ErrorNote error={error} />}
        {problem && <p role="status">{problem}</p>}
      </div>
    </Dialog>
  );
}

export const fieldNames = () => ({
  title: t("Title"),
  width: t("Width in columns"),
  height: t("Height in rows"),
  place: t("Column and row"),
  note: t("Note text"),
  chart: t("Chart type"),
  add_note: t("Add a note"),
});

export function Compared({ before, after, label }: { before: string; after: string; label: string }) {
  return (
    <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
      <div className="rounded-md bg-wash p-2">
        <p className="text-xs text-mute">{t("Current")}</p>
        <p className="whitespace-pre-wrap">{before || "—"}</p>
      </div>
      <div className="rounded-md bg-wash p-2">
        <p className="text-xs text-mute">{label}</p>
        <p className="whitespace-pre-wrap font-medium">{after || "—"}</p>
      </div>
    </div>
  );
}

function Change({
  scope,
  edit,
  checked,
  disabled,
  onChange,
}: {
  scope: Selection;
  edit: Edit;
  checked: boolean;
  disabled: boolean;
  onChange: (on: boolean) => void;
}) {
  const item = scope.context.cards[edit.card - 1];
  const duplicate = item && scope.context.cards.some((c) => c !== item && c.title === item.title);
  const label =
    fieldNames()[edit.field] +
    " · " +
    (duplicate ? t("Card {n}", { n: edit.card }) + " · " : "") +
    (item?.title ?? t("Next steps"));
  return (
    <div className="space-y-2 rounded-lg border border-line p-3">
      <Checkbox label={label} disabled={disabled} checked={checked} onChange={onChange} />
      <Compared before={before(scope, edit)} after={edit.value} label={t("Suggested")} />
    </div>
  );
}
