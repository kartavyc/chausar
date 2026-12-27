import { Ellipsis, Plus } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Watched } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Empty,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Menu,
  Row,
  Section,
  Segmented,
  Select,
  Time,
  toast,
} from "@/kit";
import { useMay } from "@/shell/role";

type Kind = "page" | "competitor" | "market" | "conversation";

/**
 * Pages, competitors and markets Chausar looks at once a day. A change becomes something worth
 * looking at on Home, with where it was seen; what the page says stays marked as from outside.
 */
export function Watching() {
  const list = useOp("watches.list", {}, { topics: ["watches", "insights"] });
  const may = useMay("watches.save");
  const [adding, setAdding] = useState(false);
  return (
    <>
      <Section
        title={t("Watched for you")}
        aside={
          may && (
            <Button size="sm" icon={Plus} onClick={() => setAdding(true)}>
              {t("Watch something")}
            </Button>
          )
        }
      >
        <p className="pb-3 text-sm text-mute">
          {t(
            "Pages are looked at once a day, records, dates and conversations every hour. You hear once when something really changed, with what it was and what it is now. A competitor or a market uses a search service, within its monthly allowance.",
          )}
        </p>
        <Load query={list}>
          {(ws) =>
            ws.length === 0 ? (
              <Empty title={t("Nothing is watched yet")}>
                {t("Name a page, a competitor or a market, and Chausar tells you when it changes.")}
              </Empty>
            ) : (
              <List>
                {ws.map((w) => (
                  <One key={w.id} w={w} may={may} />
                ))}
              </List>
            )
          }
        </Load>
      </Section>
      {adding && <AddWatch onClose={() => setAdding(false)} />}
    </>
  );
}

const kindWords = (k: string): string =>
  k === "record"
    ? t("A record, every hour")
    : k === "due"
      ? t("A date, every hour")
      : k === "conversation"
        ? t("A conversation, every hour")
        : "";

function One({ w, may }: { w: Watched; may: boolean }) {
  const look = useAction("watches.look", {
    quiet: true,
    onSuccess: (r) =>
      toast(r.raised ? t("Something changed. It is on Home.") : (said(r.watch.last_note) ?? t("Looked."))),
  });
  const pause = useAction("watches.pause");
  const resume = useAction("watches.resume");
  const remove = useAction("watches.remove");
  const paused = w.state === "paused";
  return (
    <Row
      title={w.subject}
      sub={
        <>
          {w.url ?? w.query ?? kindWords(w.kind)}
          {paused && ` · ${t("Paused")}`}
          {w.last_note && ` · ${said(w.last_note)}`}
        </>
      }
      meta={
        w.last_checked_at ? (
          <span className="text-mute">
            {t("Looked")} <Time at={w.last_checked_at} />
          </span>
        ) : (
          <span className="text-mute">{t("Not looked at yet")}</span>
        )
      }
      showActions
      actions={
        may && (
          <>
            {!paused && (
              <Button size="sm" busy={look.isPending} onClick={() => look.mutate({ id: w.id })}>
                {t("Look now")}
              </Button>
            )}
            <Menu
              label={t("More")}
              trigger={<IconButton size="sm" icon={Ellipsis} label={t("More")} />}
              items={[
                paused
                  ? { label: t("Watch again"), onSelect: () => resume.mutate({ id: w.id }) }
                  : { label: t("Stop watching for now"), onSelect: () => pause.mutate({ id: w.id }) },
                { label: t("Stop watching"), onSelect: () => remove.mutate({ id: w.id }) },
              ]}
            />
          </>
        )
      }
    />
  );
}

function AddWatch({ onClose }: { onClose: () => void }) {
  const [kind, setKind] = useState<Kind>("page");
  const [subject, setSubject] = useState("");
  const [where, setWhere] = useState("");
  const [thread, setThread] = useState<string>();
  const talks = useHas("inbox.threads");
  const threads = useOp("inbox.threads", { limit: 30 }, { enabled: kind === "conversation" });
  const save = useAction("watches.save", { quiet: true, onSuccess: onClose });
  const talk = kind === "conversation";
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (talk) {
      save.mutate({ subject: subject.trim(), kind, target: thread ?? null });
      return;
    }
    save.mutate({
      subject: subject.trim(),
      kind,
      url: kind === "page" ? where.trim() : null,
      query: kind === "page" ? null : where.trim(),
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Watch something")}
      width="sm"
      actions={
        <Button
          kind="primary"
          type="submit"
          form="watch-add"
          busy={save.isPending}
          why={(!subject.trim() || !(talk ? thread : where.trim())) && t("Fill in both first")}
        >
          {t("Watch")}
        </Button>
      }
    >
      <form id="watch-add" onSubmit={submit} className="flex flex-col gap-4">
        <Segmented
          label={t("What")}
          value={kind}
          onChange={(v) => setKind(v as Kind)}
          options={[
            { value: "page", label: t("A page") },
            { value: "competitor", label: t("A competitor") },
            { value: "market", label: t("A market") },
            ...(talks ? [{ value: "conversation", label: t("A conversation") }] : []),
          ]}
        />
        <Field label={t("Name")}>
          <Input value={subject} onChange={(e) => setSubject(e.target.value)} maxLength={120} />
        </Field>
        {talk ? (
          <Field
            label={t("Conversation")}
            hint={t(
              "Chausar looks every hour and tells you once when a message comes in or a reply goes out.",
            )}
            error={save.error && said(save.error.message)}
          >
            <Select
              value={thread}
              onChange={(v) => {
                setThread(v);
                const th = threads.data?.find((x) => x.id === v);
                if (!subject.trim() && th) setSubject(th.person_name ?? th.subject ?? "");
              }}
              options={(threads.data ?? []).map((x) => ({
                value: x.id,
                label: x.person_name ?? x.subject ?? t("A conversation"),
              }))}
            />
          </Field>
        ) : (
          <Field
            label={kind === "page" ? t("Web address") : t("Words to search for")}
            error={
              save.error && (
                <>
                  {said(save.error.message)} {save.error.recovery && said(save.error.recovery)}
                </>
              )
            }
            hint={
              kind === "page"
                ? t("Chausar reads the page once a day and compares it with the day before.")
                : t("Needs Exa or Firecrawl in Connections, with a monthly allowance.")
            }
          >
            <Input
              value={where}
              onChange={(e) => setWhere(e.target.value)}
              placeholder={kind === "page" ? "https://" : undefined}
              inputMode={kind === "page" ? "url" : undefined}
            />
          </Field>
        )}
      </form>
    </Dialog>
  );
}
