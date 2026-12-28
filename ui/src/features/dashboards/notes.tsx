import { cardPage, hasReports } from "./report-data";
/** Around a dashboard: earlier versions, comments, and the numbers being watched. */
import { useEffect, useState } from "react";
import type { Comment, Dashboard } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, List, Load, Row, Select, Textarea, Time, confirm } from "@/kit";
import { DraftRevision } from "./draft-revision";
import { RequestStatus, canRequest } from "./revision-request";
import { ReviewBoard, useReview } from "./review";
import { draftable } from "./revision";
import { useMay, useOwner } from "@/shell/role";

/** Who did it, in words. */
export function who(actor: string): string {
  if (actor === "owner") return t("You");
  if (actor.startsWith("agent:")) return t("An agent");
  if (actor.startsWith("system:")) return t("Chausar");
  return t("A team member");
}

export function Versions({ d, close }: { d: Dashboard; close: () => void }) {
  const list = useOp("dashboards.versions", { id: d.id }, { topics: ["dashboards"] });
  const owner = useOwner();
  const may = useMay("dashboards.restore");
  const restore = useAction("dashboards.restore", { onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Earlier versions")}
      about={
        !owner && hasReports(d)
          ? t("You can go back only if the reports in both versions match.")
          : t("Going back makes a new version. Nothing is lost.")
      }
      actions={<Button onClick={close}>{t("Close")}</Button>}
    >
      <Load query={list} empty={<p className="text-mute">{t("Nothing yet")}</p>}>
        {(all) => (
          <List>
            {all.map((v) => (
              <Row
                key={v.version}
                title={
                  <span className="[overflow-wrap:anywhere]">
                    {t("Version {n}", { n: v.version })}
                    {v.version === d.version ? ` · ${t("This one")}` : ""}
                  </span>
                }
                sub={
                  <>
                    {who(v.actor)}
                    {v.note ? `, ${v.note}` : ""} · <Time at={v.at} />
                  </>
                }
                meta={
                  !may || v.version === d.version ? undefined : (
                    <Button
                      size="sm"
                      busy={restore.isPending && restore.variables?.version === v.version}
                      why={!may && t("Only people who can make dashboards can do this")}
                      onClick={async () => {
                        if (
                          await confirm({
                            title: t("Go back to version {n}?", { n: v.version }),
                            about: t("The dashboard becomes as it was then. The version now is kept."),
                            action: t("Go back"),
                          })
                        )
                          restore.mutate({ id: d.id, version: v.version, current: d.version });
                      }}
                    >
                      {t("Go back to this")}
                    </Button>
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
    </Dialog>
  );
}

/** Who wrote a comment, for the person reading. The engine lets others resolve only their own. */
function author(c: Comment, owner?: boolean): string {
  if (owner) return who(c.actor);
  if (c.may_resolve) return t("You");
  return c.actor === "owner" ? t("The owner") : who(c.actor);
}

export function Comments({ d, close, widget }: { d: Dashboard; close: () => void; widget?: string }) {
  const list = useOp(
    "dashboards.comments",
    { id: d.id },
    { topics: ["dashboards", "dashboard_comments", "dashboard_revisions"] },
  );
  const may = useMay("dashboards.comment");
  const owner = useOwner();
  const [text, setText] = useState("");
  // What is being commented on: the version on screen when the first word was written.
  const [kept, look] = useState(d);
  const read = text ? kept : d;
  const [about, choose] = useState(widget ?? "");
  const [resolved, showResolved] = useState(false);
  const [from, draftFrom] = useState<Comment>();
  const [original, askOriginal] = useState<Comment>();
  const hasAsk = useHas("dashboards.revision_ask");
  const hasBrief = useHas("dashboards.revision_brief");
  const hasStop = useHas("dashboards.revision_stop");
  const canAsk = owner === true && hasAsk && hasBrief && hasStop;
  const pages = useOp(
    "dashboards.page_routines",
    { id: d.id },
    {
      enabled: canAsk,
      topics: ["conversations", "agents"],
    },
  );
  const origins = !pages.error && canAsk ? (pages.data ?? []) : [];
  // Private drafts have no workspace event. Check when reopening a cached discussion,
  // then watch only while an answer is due.
  const waiting = owner && list.data?.some((c) => c.request?.state === "working");
  const { refetch } = list;
  useEffect(() => {
    if (owner) void refetch({ cancelRefetch: false });
  }, [d.id, owner, refetch]);
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(() => void refetch({ cancelRefetch: false }), 2000);
    return () => clearInterval(timer);
  }, [waiting, refetch]);
  const [draft, openDraft] = useState<Comment>();
  const add = useAction("dashboards.comment", { quiet: true, onSuccess: () => setText("") });
  const mayResolve = useMay("dashboards.comment_resolve");
  const resolve = useAction("dashboards.comment_resolve");
  const cards = read.pages.flatMap((p) => (p.widgets ?? []).map((w) => ({ page: p, w })));
  const titleOf = (id?: string | null) =>
    d.pages.flatMap((p) => p.widgets ?? []).find((w) => w?.id === id)?.title ?? null;
  const [reviewing, review] = useState(false);
  const suggest = useReview();
  const canReview = suggest && d.pages.some(cardPage);
  const canDraft = useHas("dashboards.revision_draft") && suggest && owner === true;
  const back = () => {
    draftFrom(undefined);
    askOriginal(undefined);
    openDraft(undefined);
    void list.refetch();
  };
  if (original && canAsk)
    return <ReviewBoard d={d} from={original} origins={origins} close={back} saved={back} />;
  if (from && canDraft) return <ReviewBoard d={d} from={from} close={back} saved={back} />;
  if (draft?.draft && owner)
    return <DraftRevision d={d} revision={draft.draft} comment={draft.text} close={back} done={back} />;
  if (reviewing && canReview)
    return <ReviewBoard d={d} widget={widget} close={() => review(false)} saved={close} />;
  const all = (list.data ?? []).filter((c) => !widget || c.widget_id === widget);
  const closed = all.filter((c) => c.state === "resolved");
  const shown = resolved ? all : all.filter((c) => c.state !== "resolved");
  const stale = read.version !== d.version;
  const gone = !!about && !cards.some(({ w }) => w.id === about);

  async function settle(c: Comment) {
    const resolving = c.state !== "resolved";
    if (
      resolving &&
      owner &&
      (c.draft || c.request?.state === "working") &&
      !(await confirm(
        c.draft
          ? {
              title: t("Resolve and discard the draft?"),
              about: t("The draft made from this comment has not been published."),
              action: t("Resolve"),
            }
          : {
              title: t("Resolve and stop the request?"),
              about: t("The agent is still working. Its answer will be discarded."),
              action: t("Resolve"),
            },
      ))
    )
      return;
    resolve.mutate(
      { id: d.id, comment: c.id, resolved: resolving, stamp: c.stamp, draft: c.draft ?? null },
      // Someone else may have been first. Show how it stands either way.
      { onSettled: () => void list.refetch() },
    );
  }

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={widget ? t("Comments on {widget}", { widget: t(titleOf(widget) ?? "") }) : t("Comments")}
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          {canReview && <Button onClick={() => review(true)}>{t("Suggest edits")}</Button>}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {canAsk && pages.error && <ErrorNote error={pages.error} onRetry={() => void pages.refetch()} />}
        {list.data && list.error && <ErrorNote error={list.error} onRetry={() => void list.refetch()} />}
        <Load query={list}>
          {() =>
            shown.length === 0 ? (
              <p className="text-mute">{closed.length ? t("No open comments") : t("No comments yet")}</p>
            ) : (
              <List>
                {shown.map((c) => {
                  const section = c.section ?? titleOf(c.widget_id);
                  const open = c.state !== "resolved";
                  const working = owner && c.request?.state === "working";
                  const available = !list.error && !working && !c.draft && draftable(d, c);
                  const busy = resolve.isPending && resolve.variables?.comment === c.id;
                  return (
                    <Row
                      key={c.id}
                      title={<span className="whitespace-pre-wrap [overflow-wrap:anywhere]">{c.text}</span>}
                      sub={
                        <span className="whitespace-normal [overflow-wrap:anywhere]">
                          {author(c, owner)} · {section ? t(section) : t("Whole dashboard")}
                          {c.version != null && ` · ${t("Version {n}", { n: c.version })}`} ·{" "}
                          <Time at={c.at} />
                          {!open && ` · ${t("Resolved")}`}
                          {c.published_version != null &&
                            ` · ${t("Published as version {n}", { n: c.published_version })}`}
                          {open && c.version != null && !c.current && ` · ${t("Changed since this comment")}`}
                        </span>
                      }
                    >
                      {owner && open && c.request && !c.draft && (
                        <RequestStatus
                          key={c.request.id}
                          d={d}
                          request={c.request}
                          canStop={hasStop}
                          refresh={() => void list.refetch()}
                        />
                      )}
                      <div className="flex flex-wrap gap-2 pb-2">
                        {owner && c.draft && (
                          <Button
                            size="sm"
                            disabled={list.isFetching || !!list.error}
                            onClick={() => openDraft(c)}
                          >
                            {t("Review draft")}
                          </Button>
                        )}
                        {available && canRequest(d, c, origins) && (
                          <Button size="sm" onClick={() => askOriginal(c)}>
                            {c.request ? t("Ask the original agent again") : t("Ask the original agent")}
                          </Button>
                        )}
                        {canDraft && available && (
                          <Button size="sm" onClick={() => draftFrom(c)}>
                            {t("Draft a revision")}
                          </Button>
                        )}
                        {mayResolve && c.may_resolve && (
                          <Button size="sm" kind="ghost" busy={busy} onClick={() => void settle(c)}>
                            {open ? t("Resolve") : t("Reopen")}
                          </Button>
                        )}
                      </div>
                    </Row>
                  );
                })}
              </List>
            )
          }
        </Load>
        {closed.length > 0 && (
          <Button
            size="sm"
            kind="ghost"
            className="self-start"
            aria-expanded={resolved}
            onClick={() => showResolved(!resolved)}
          >
            {resolved ? t("Hide resolved comments") : t("Show resolved comments ({n})", { n: closed.length })}
          </Button>
        )}
        {may && (
          <>
            {!widget && (
              <Field label={t("Comment on")}>
                <Select
                  value={about}
                  onChange={choose}
                  options={[
                    { value: "", label: t("Whole dashboard") },
                    ...cards.map(({ page, w }) => ({
                      value: w.id ?? "",
                      label: `${t(page.title)} · ${t(w.title)}`,
                    })),
                  ]}
                />
              </Field>
            )}
            <Field label={t("Add a comment")}>
              <Textarea
                value={text}
                onChange={(e) => {
                  if (!text) look(d);
                  setText(e.target.value);
                }}
                rows={2}
              />
            </Field>
            {stale ? (
              <div role="status" className="flex flex-col items-start gap-2 rounded-lg bg-wash p-3">
                <p>
                  {t(
                    "The dashboard changed while this was open. Your comment is still here. Check the new version, then comment on it.",
                  )}
                </p>
                <Button
                  size="sm"
                  onClick={() => {
                    look(d);
                    add.reset();
                    if (!widget && !d.pages.some((p) => p.widgets?.some((w) => w.id === about))) choose("");
                  }}
                >
                  {t("Comment on version {n}", { n: d.version })}
                </Button>
              </div>
            ) : (
              <p className="text-sm text-mute">
                {t("Your comment will name version {n}.", { n: read.version })}
              </p>
            )}
            {add.error && <ErrorNote error={add.error} />}
            <Button
              kind="primary"
              className="self-start"
              busy={add.isPending}
              why={
                (stale && t("The dashboard changed. Check the new version first.")) ||
                (gone && t("This card is no longer on the dashboard.")) ||
                (!text.trim() && t("Write something first"))
              }
              onClick={() =>
                add.mutate({ id: d.id, text: text.trim(), widget: about || null, version: read.version })
              }
            >
              {t("Comment")}
            </Button>
          </>
        )}
      </div>
    </Dialog>
  );
}
