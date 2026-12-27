import { useOwner } from "@/shell/role";
import { cardPage, hasReports } from "./report-data";
/** Around a dashboard: earlier versions, comments, and the numbers being watched. */
import { useState } from "react";
import type { Dashboard } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, List, Load, Row, Textarea, Time, confirm } from "@/kit";
import { ReviewBoard, useReview } from "./review";
import { useMay } from "@/shell/role";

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

export function Comments({ d, close, widget }: { d: Dashboard; close: () => void; widget?: string }) {
  const list = useOp("dashboards.comments", { id: d.id }, { topics: ["dashboards"] });
  const may = useMay("dashboards.comment");
  const [text, setText] = useState("");
  const add = useAction("dashboards.comment", { quiet: true, onSuccess: () => setText("") });
  const titleOf = (id?: string | null) =>
    d.pages.flatMap((p) => p.widgets ?? []).find((w) => w?.id === id)?.title ?? null;
  const [reviewing, review] = useState(false);
  const canReview = useReview() && d.pages.some(cardPage);
  if (reviewing && canReview)
    return <ReviewBoard d={d} widget={widget} close={() => review(false)} saved={close} />;
  const shown = (list.data ?? []).filter((c) => !widget || c.widget_id === widget);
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
        {shown.length === 0 ? (
          <p className="text-mute">{t("No comments yet")}</p>
        ) : (
          <List>
            {shown.map((c) => (
              <Row
                key={c.id}
                title={<span className="whitespace-pre-wrap [overflow-wrap:anywhere]">{c.text}</span>}
                sub={
                  <>
                    {who(c.actor)}
                    {!widget && titleOf(c.widget_id) ? ` · ${t(titleOf(c.widget_id) ?? "")}` : ""} ·{" "}
                    <Time at={c.at} />
                  </>
                }
              />
            ))}
          </List>
        )}
        {may && (
          <>
            <Field label={t("Add a comment")}>
              <Textarea value={text} onChange={(e) => setText(e.target.value)} rows={2} />
            </Field>
            {add.error && <ErrorNote error={add.error} />}
            <Button
              kind="primary"
              className="self-start"
              busy={add.isPending}
              why={
                (!may && t("Only people who can comment can do this")) ||
                (!text.trim() && t("Write something first"))
              }
              onClick={() => add.mutate({ id: d.id, text: text.trim(), widget: widget ?? null })}
            >
              {t("Comment")}
            </Button>
          </>
        )}
      </div>
    </Dialog>
  );
}
