import { ArrowLeft, Pencil, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Dashboard, Page } from "@/contracts";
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
import { MoneySources } from "./report-sources";
import { outlineFor, workspaceDay, type Topic } from "./report-starters";
import { ReportFrame } from "./report-view";

type Format = "markdown" | "html";
export type ReportDraft = { base: Dashboard; page?: Page };

export function useReportAccess() {
  const owner = useOwner();
  const edit = useHasAll(["dashboards.report_save", "dashboards.report_preview", "dashboards.data"]);
  const remove = useHas("dashboards.report_remove");
  return { edit: !!owner && edit, remove: !!owner && edit && remove };
}

export function ReportActions({
  d,
  page,
  edit,
  done,
}: {
  d: Dashboard;
  page: Page;
  edit: () => void;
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
  const { base, page } = draft;
  const original = reportOf(page)?.options;
  const initial = typeof original?.body === "string" ? original.body : "";
  const kind = original?.format === "html" ? "html" : "markdown";
  const [title, rename] = useState(page?.title ?? "");
  const [format, choose] = useState<Format>(kind);
  const [body, write] = useState(initial);
  const { timezone } = useWorkspace();
  // Allow switching outlines until the first body edit. Keep any title the owner typed.
  const [outline, pick] = useState<{ topic: Topic; day: string; title: string }>();
  const [preview, review] = useState<string>();
  const [error, fail] = useState<EngineError>();
  const [busy, setBusy] = useState(false);
  const call = useCall();
  const connected = useStatus().state === "online";
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  const [conflict, blocked] = useState(false);
  const stale = current.version !== base.version || conflict;
  const dirty = title !== (page?.title ?? "") || format !== kind || body !== initial;
  const long = new TextEncoder().encode(body).length > 65536;
  const invalid = !title.trim() || [...title.trim()].length > 120 || long || !body.trim();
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
    if (!connected || pending.current || invalid || stale) return;
    const guard = new AbortController();
    pending.current = guard;
    setBusy(true);
    fail(undefined);
    try {
      if (preview === undefined) {
        const result = await call("dashboards.report_preview", { format, body }, guard.signal);
        if (!guard.signal.aborted) review(result.html);
      } else {
        if (!dirty || !preview) return;
        const board = await call(
          "dashboards.report_save",
          { id: base.id, version: base.version, page: page?.id, title: title.trim(), format, body },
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
        if (issue.code === "conflict") blocked(true);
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
      title={page ? t("Edit report") : t("Add report")}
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
            disabled={!connected || stale || invalid || (preview !== undefined && (!dirty || !preview))}
          >
            {preview !== undefined ? t("Save report") : t("Preview report")}
          </Button>
        </>
      }
    >
      <div className="flex min-w-0 flex-col gap-3">
        {stale ? (
          <p role="alert" className="rounded-md bg-wait-soft p-3 text-sm">
            {t("The dashboard changed. Copy your source before closing, then reopen the latest version.")}
          </p>
        ) : error ? (
          <ErrorNote error={error} />
        ) : !connected ? (
          <p role="status">{t("Reconnect to preview or save.")}</p>
        ) : null}
        {preview !== undefined ? (
          <>
            <h3 className="text-lg font-semibold wrap-anywhere">{title.trim()}</h3>
            <ReportFrame
              title={t("Report preview")}
              html={preview}
              className="h-[46dvh] w-full rounded-lg border border-line"
            />
            {base.published && (
              <p className="text-sm text-fg2">{t("Existing snapshot links will keep the previous copy.")}</p>
            )}
          </>
        ) : (
          <>
            {!page && format === "markdown" && (!body || outline) && !busy && !stale && (
              <div className="space-y-2">
                <h3 className="font-medium">{t("Start with an outline")}</h3>
                <StarterChoices
                  selected={outline?.topic}
                  choose={(topic) => {
                    const day = workspaceDay(timezone);
                    const next = outlineFor(topic, day);
                    fail(undefined);
                    if (!title.trim() || title === outline?.title) rename(next.title);
                    write(next.body);
                    pick({ topic, day, title: next.title });
                  }}
                />
              </div>
            )}
            {outline?.topic === "figures" && format === "markdown" && !busy && connected && !stale && (
              <MoneySources
                insert={(text) => {
                  write(outlineFor("figures", outline.day, text).body);
                  pick(undefined);
                  fail(undefined);
                }}
              />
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
                  { value: "html", label: "HTML" },
                ]}
                onChange={(value) => {
                  if (!busy) {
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
                onChange={(e) => {
                  fail(undefined);
                  pick(undefined);
                  write(e.target.value);
                }}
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
