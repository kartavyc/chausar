import { ArrowLeft, Pencil, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Dashboard, Page, ReportPreview } from "@/contracts";
import {
  type EngineError,
  asError,
  useAction,
  useCall,
  useHas,
  useHasAll,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  Segmented,
  Textarea,
  confirm,
  toast,
} from "@/kit";
import { useOwner } from "@/shell/role";
import { reportOf } from "./report-data";
import { StarterChoices } from "./report-requests";
import { ReportCalendar, CalendarNotice, useReportCalendar } from "./report-calendar";
import { ReportInbox, useReportInbox, withInbox } from "./report-inbox";
import { ReviewMoney, useMoneyCheck } from "./report-money";
import { useResearchCheck } from "./report-research";
import { type CheckedReport, CheckedSources, useCheckedReport } from "./report-run";
import { ReportBuilder } from "./report-builder";
import { outlineFor, workspaceDay, type Notes, type Topic } from "./report-starters";
import { ReportDetails, SourceChanges } from "./report-changes";
import { ReportHistory, sourceOf, type ReportCopy } from "./report-history";
import { PreviewNote, staticNote } from "./report-reading";
import { ReportFrame } from "./report-view";

type Format = "markdown" | "html";
export type ReportDraft = {
  base: Dashboard;
  page?: Page;
  copy?: ReportCopy;
  topic?: Topic;
  brief?: CheckedReport;
};

export function useReportAccess() {
  const owner = useOwner();
  const edit = useHasAll([
    "dashboards.get",
    "dashboards.report_save",
    "dashboards.report_preview",
    "dashboards.data",
  ]);
  const remove = useHas("dashboards.report_remove");
  return { edit: !!owner && edit, remove: !!owner && edit && remove };
}

export function ReportActions({
  d,
  page,
  edit,
  copy,
  done,
}: {
  d: Dashboard;
  page: Page;
  edit: () => void;
  copy?: (source: ReportCopy) => void;
  done: (id: string) => void;
}) {
  const rights = useReportAccess();
  const online = useStatus().state === "online";
  const remove = useAction("dashboards.report_remove", { quiet: true });
  const id = page.id;
  if (!id || !rights.edit || !online) return null;
  return (
    <>
      <Button
        size="sm"
        icon={Pencil}
        disabled={remove.isPending || typeof reportOf(page)?.options?.body !== "string"}
        onClick={edit}
      >
        {t("Edit report")}
      </Button>
      {copy && sourceOf(page) && (
        <Button size="sm" disabled={remove.isPending} onClick={() => copy({ page, version: d.version })}>
          {t("Make a copy")}
        </Button>
      )}
      <ReportHistory d={d} page={page} copy={copy} />
      {rights.remove && (
        <IconButton
          label={t("Remove report")}
          icon={Trash2}
          disabled={d.pages.length < 2 || remove.isPending}
          onClick={async () => {
            if (
              !(await confirm({
                title: t("Remove {name}?", { name: page.title }),
                about: t(
                  "This removes the report from the dashboard. Copies already downloaded or shared by link stay as they are.",
                ),
                action: t("Remove report"),
              }))
            )
              return;
            remove.mutate(
              { id: d.id, version: d.version, page: id },
              { onSuccess: (board) => done(board.pages[0]?.id ?? "") },
            );
          }}
        />
      )}
      {remove.error && <ErrorNote error={remove.error} />}
    </>
  );
}

function startOutline(topic: Topic, zone: string) {
  const day = workspaceDay(zone);
  const notes: Notes = {};
  return { topic, day, zone, notes, ...outlineFor(topic, day, notes, zone) };
}

export function ReportEditor({
  draft,
  current,
  close,
  done,
}: {
  draft: ReportDraft;
  current: Dashboard;
  close: () => void;
  done: (id: string) => void;
}) {
  const { base, page, copy } = draft;
  const brief = useCheckedReport(draft.brief);
  const original = sourceOf(page ?? copy?.page);
  const initial = original?.body ?? "";
  const kind = original?.format === "html" ? "html" : "markdown";
  const { timezone } = useWorkspace();
  const [outline, pick] = useState(() =>
    draft.topic && !page ? startOutline(draft.topic, timezone) : undefined,
  );
  const [title, rename] = useState(() =>
    copy
      ? [...t("Copy of {name}", { name: copy.page.title })].slice(0, 120).join("")
      : (page?.title ?? brief?.report.draft.title ?? outline?.title ?? ""),
  );
  const [format, choose] = useState<Format>(kind);
  const [manual, write] = useState(initial);
  // Keep the exact text reviewed, even if the workspace time zone changes while the preview is open.
  const inbox = useReportInbox();
  const money = useMoneyCheck();
  const research = useResearchCheck(outline?.topic === "research" ? outline.notes.records : undefined);
  const [error, fail] = useState<EngineError>();
  const calendar = useReportCalendar(withInbox(brief?.body ?? outline?.body ?? manual, inbox.selected), () =>
    fail(undefined),
  );
  const { body } = calendar;
  const checked = !!brief || !!calendar.check || !!research.check || !!inbox.selected.length || !!money.item;
  const content = {
    format,
    body,
    ...(brief && { brief: brief.check }),
    ...(calendar.check && { calendar: calendar.check }),
    ...(research.check && { research: research.check }),
  };
  const editText = (value: string) => {
    fail(undefined);
    pick(undefined);
    inbox.set([]);
    inbox.show(false);
    calendar.set([]);
    calendar.choose(undefined);
    if (money.item && value.split(money.item.text).length !== 2) money.track();
    write(value);
  };
  // The first entry locks the choice so a new outline can't erase the owner's answers.
  const started = !!(
    calendar.check ||
    inbox.selected.length ||
    outline?.notes.amounts ||
    outline?.notes.records?.length ||
    Object.values(outline?.notes.answers ?? {}).some(Boolean)
  );
  const [preview, review] = useState<ReportPreview>();
  if (preview && (calendar.stale || research.unavailable)) review(undefined);
  const [busy, setBusy] = useState(false);
  const call = useCall();
  const connected = useStatus().state === "online";
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  const [conflict, blocked] = useState(false);
  const stale = current.version !== base.version || conflict;
  const dirty = !!copy || title !== (page?.title ?? "") || format !== kind || body !== initial;
  const long = new TextEncoder().encode(body).length > 65536;
  const invalid =
    brief?.check.rows.length === 0 || !title.trim() || [...title.trim()].length > 120 || long || !body.trim();
  const closeDraft = async () => {
    if (pending.current) return;
    if (
      !dirty ||
      (await confirm({
        title: t("Discard report changes?"),
        about: t("Your edits have not been saved."),
        action: t("Discard changes"),
      }))
    )
      close();
  };
  const next = async () => {
    if (
      !connected ||
      pending.current ||
      invalid ||
      stale ||
      calendar.stale ||
      calendar.duplicate ||
      research.unavailable
    )
      return;
    const guard = new AbortController();
    pending.current = guard;
    setBusy(true);
    fail(undefined);
    try {
      if (!(await inbox.verify()) || guard.signal.aborted || !(await money.verify(guard.signal))) {
        if (!guard.signal.aborted) review(undefined);
        return;
      }
      if (guard.signal.aborted) return;
      if (preview === undefined) {
        const result = await call("dashboards.report_preview", content, guard.signal);
        if (!guard.signal.aborted) review(result);
      } else {
        if (!dirty || !preview?.html) return;
        const board = await call(
          "dashboards.report_save",
          { id: base.id, version: base.version, page: page?.id, title: title.trim(), ...content },
          guard.signal,
        );
        if (guard.signal.aborted) return;
        const target =
          page?.id ??
          board.pages.find((p) => !base.pages.some((prev) => prev.id === p.id) && reportOf(p))?.id;
        done(target ?? "");
        toast(t("Report saved"));
      }
    } catch (e) {
      if (!guard.signal.aborted) {
        const issue = asError(e);
        if (issue.get("source") === "run") {
          review(undefined);
          fail(issue);
        } else if (issue.get("source") === "calendar") {
          review(undefined);
          await calendar.q.refetch();
          if (!guard.signal.aborted) fail(issue);
        } else if (issue.get("source") === "research") {
          review(undefined);
          if (!(await research.showChange(guard.signal)) && !guard.signal.aborted) fail(issue);
        } else if (issue.code === "conflict") blocked(true);
        else fail(issue);
      }
    } finally {
      pending.current = null;
      if (!guard.signal.aborted) setBusy(false);
    }
  };
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => {
        if (!o) void closeDraft();
      }}
      title={copy ? t("Make a copy") : page ? t("Edit report") : t("Add report")}
      about={t(
        "Anyone who can open this dashboard can read the report. New downloads and shared snapshots include it.",
      )}
      actions={
        <>
          <Button kind="ghost" disabled={busy} onClick={() => void closeDraft()}>
            {t("Cancel")}
          </Button>
          {preview !== undefined && (
            <Button icon={ArrowLeft} disabled={busy} onClick={() => review(undefined)}>
              {t("Source")}
            </Button>
          )}
          <Button
            kind="primary"
            busy={busy}
            onClick={() => void next()}
            disabled={
              !connected ||
              stale ||
              calendar.stale ||
              calendar.duplicate ||
              inbox.stale ||
              money.stale ||
              research.unavailable ||
              invalid ||
              (preview !== undefined && (!dirty || !preview?.html))
            }
          >
            {preview !== undefined ? t("Save report") : t("Preview report")}
          </Button>
        </>
      }
    >
      <div className="flex min-w-0 flex-col gap-3">
        {copy && (
          <p className="text-sm wrap-anywhere">
            {t(
              "New page from {name} · version {n}. Check the dates and figures. The original stays unchanged.",
              { name: copy.page.title, n: copy.version },
            )}
          </p>
        )}
        {(draft.topic || brief) && (
          <p className="text-sm font-medium wrap-anywhere">
            {t("Dashboard · {name}", { name: t(base.title) })}
          </p>
        )}
        {stale ? (
          <p role="alert" className="rounded-md bg-wait-soft p-3 text-sm">
            {t("The dashboard changed. Copy your source before closing, then reopen the latest version.")}
          </p>
        ) : error ? (
          <ErrorNote error={error} />
        ) : !connected ? (
          <p role="status">{t("Reconnect to preview or save.")}</p>
        ) : null}
        {money.item && (
          <p
            role={money.stale ? "alert" : undefined}
            className={money.stale ? "rounded-md bg-wait-soft p-3 text-sm" : "text-sm text-fg2"}
          >
            {money.stale
              ? t(
                  "Money figures or source records changed or are unavailable. Review the figures again before saving.",
                )
              : t(
                  "We check the inserted totals and source records before preview and save. Editing these figures turns them into plain text.",
                )}
          </p>
        )}
        {money.item && !busy && !preview && !stale && (
          <div>
            <Button
              size="sm"
              onClick={() => {
                if (outline) {
                  const notes = { ...outline.notes, amounts: undefined };
                  pick({
                    ...outline,
                    notes,
                    body: outlineFor(outline.topic, outline.day, notes, outline.zone).body,
                  });
                } else write(manual.replace(money.item!.text, ""));
                money.track();
                fail(undefined);
              }}
            >
              {t("Remove inserted figures")}
            </Button>
          </div>
        )}
        {inbox.stale && (
          <p role="alert" className="rounded-md bg-wait-soft p-3 text-sm">
            {t("Check your Inbox choices before continuing. The report text hasn’t changed.")}
          </p>
        )}
        {preview !== undefined ? (
          <>
            <h3 className="text-lg font-semibold wrap-anywhere">{title.trim()}</h3>
            <p className="text-sm text-fg2">{staticNote()}</p>
            <PreviewNote result={preview} />
            {original && (
              <ReportDetails label={t("Review changes")}>
                <SourceChanges
                  before={original}
                  after={{ title: title.trim(), format, body }}
                  preview={preview}
                  from={t("Saved · Version {n}", { n: copy?.version ?? base.version })}
                  to={t("Your draft")}
                />
              </ReportDetails>
            )}
            <ReportFrame
              title={t("Report preview")}
              html={preview.html}
              className="h-[46dvh] w-full rounded-lg border border-line"
            />
            {base.published && (
              <p className="text-sm text-fg2">{t("Existing snapshot links will keep the previous copy.")}</p>
            )}
          </>
        ) : (
          <>
            {brief && !busy && <CheckedSources review={brief} />}
            {!brief &&
              !page &&
              format === "markdown" &&
              (!body || (outline && !started)) &&
              !busy &&
              !stale && (
                <div className="space-y-2">
                  <h3 className="font-medium">{t("Start with an outline")}</h3>
                  <StarterChoices
                    selected={outline?.topic}
                    choose={(topic) => {
                      calendar.choose(undefined);
                      const next = startOutline(topic, timezone);
                      fail(undefined);
                      if (!title.trim() || title === outline?.title) rename(next.title);
                      pick(next);
                    }}
                  />
                </div>
              )}
            {outline && format === "markdown" && !busy && connected && !stale && (
              <ReportBuilder
                key={outline.topic}
                track={money.track}
                research={research}
                topic={outline.topic}
                notes={outline.notes}
                change={(notes) => {
                  pick({
                    ...outline,
                    notes,
                    body: outlineFor(outline.topic, outline.day, notes, outline.zone).body,
                  });
                  fail(undefined);
                }}
              />
            )}
            {!brief &&
              format === "markdown" &&
              connected &&
              !stale &&
              !busy &&
              (!outline || !!outline.notes.amounts) && (
                <ReviewMoney
                  source={outline?.body ?? manual}
                  tracked={money.item?.text}
                  insert={(item, text) => {
                    money.track(item);
                    fail(undefined);
                    if (outline)
                      pick({ ...outline, notes: { ...outline.notes, amounts: item.text }, body: text });
                    else write(text);
                  }}
                />
              )}
            {!brief && format === "markdown" && connected && !stale && !busy && (
              <>
                {outline?.topic !== "research" && outline?.topic !== "figures" && (
                  <ReportCalendar calendar={calendar} topic={outline?.topic} day={outline?.day} />
                )}
                <ReportInbox inbox={inbox} original={outline ? undefined : manual} />
              </>
            )}
            <div className="flex flex-wrap items-end gap-3">
              <Field className="min-w-40 flex-1" label={t("Report title")}>
                <Input
                  value={title}
                  disabled={busy}
                  onChange={(e) => {
                    fail(undefined);
                    rename(e.target.value);
                  }}
                />
              </Field>
              <Segmented<Format>
                label={t("Report format")}
                value={format}
                options={[
                  { value: "markdown", label: "Markdown" },
                  {
                    value: "html",
                    label: "HTML",
                    disabled: checked,
                  },
                ]}
                onChange={(value) => {
                  if (!busy && !checked) {
                    fail(undefined);
                    choose(value);
                  }
                }}
              />
            </div>
            {[...title.trim()].length > 120 && (
              <p role="alert" className="text-sm">
                {t("Use at most 120 characters for the title.")}
              </p>
            )}
            <CalendarNotice calendar={calendar} inbox={inbox} busy={busy} convert={() => editText(body)} />
            <Field
              label={t("Report source")}
              hint={
                format === "html"
                  ? t(
                      "Use simple styles, tables and static charts. Leave out links, images, forms and scripts.",
                    )
                  : t("Use headings, lists, checklists and tables. Leave out links, images and HTML.")
              }
            >
              <Textarea
                disabled={busy}
                value={body}
                readOnly={!!brief || !!calendar.check}
                onChange={(e) => editText(e.target.value)}
                spellCheck={false}
                className="min-h-48 font-mono text-sm leading-relaxed"
                maxRows={16}
                placeholder={format === "html" ? t("<h2>Highlights</h2>") : t("## Highlights")}
              />
            </Field>
            {long && (
              <p role="alert" className="text-sm">
                {t("Keep the report under 64 KB.")}
              </p>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
