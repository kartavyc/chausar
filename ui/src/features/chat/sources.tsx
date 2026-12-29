/**
 * Under an answer: what it rests on, from what its work really opened. A quiet line, "3 sources",
 * that opens the list. Links in the answer that nobody opened are said to be not checked.
 */
import { ChevronRight, Database, FileText, Globe, Mail, Search } from "lucide-react";
import { useId, useState } from "react";
import type { Message, Output } from "@/engine";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, cx } from "@/kit";
import { useCan } from "@/shell/role";
import { canOpen, openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { AttachmentPreview } from "./apps";
import { citedFile } from "./source-file";
import { ChatWebLink } from "./web-link";

type Sources = Output<"messages.sources">;
type Source = Sources["sources"][number];
const icons = { page: Globe, file: FileText, record: Database, message: Mail, search: Search } as const;

const host = (url: string) => {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
};

/** For an agent's finished answer. */
export function MessageSources({ message: m }: { message: Message }) {
  const on = m.sender.kind === "agent" && m.state !== "writing";
  const q = useOp("messages.sources", { id: m.id }, { enabled: on, topics: ["runs"] });
  return on && q.data ? <SourcesLine data={q.data} run={m.run_id ?? undefined} fromChat /> : null;
}

/** For what a run wrote, such as a workflow's agent step: its output carries the run's id. */
export function RunSources({ output }: { output: unknown }) {
  const id = (output as { run_id?: unknown } | null)?.run_id;
  const q = useOp(
    "runs.sources",
    { id: typeof id === "string" ? id : "" },
    { enabled: typeof id === "string" },
  );
  return q.data ? <SourcesLine data={q.data} run={typeof id === "string" ? id : undefined} /> : null;
}

function SourcesLine({
  data,
  className,
  run,
  fromChat,
}: {
  data: Sources;
  className?: string;
  run?: string;
  fromChat?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const list = useId();
  const n = data.sources.length;
  const unchecked = data.links.filter((l) => !l.checked);
  const loose = data.marks.filter((m) => m.source == null);
  if (!n && !unchecked.length && !loose.length) return null;
  return (
    <div className={cx("mt-1 text-sm", className)}>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={list}
        onClick={() => setOpen(!open)}
        className="-ml-1.5 flex min-h-6 items-center gap-1.5 rounded-md px-1.5 py-0.5 text-mute hover:bg-hover hover:text-fg touch:py-2"
      >
        <ChevronRight size={14} className={cx("transition-transform", open && "rotate-90")} aria-hidden />
        <span>
          {[
            n ? tn(n, "1 source", "{n} sources") : t("No sources"),
            unchecked.length > 0 && tn(unchecked.length, "1 link not checked", "{n} links not checked"),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </button>
      {open && (
        <div id={list} className="mt-1 flex flex-col gap-2 pl-5">
          {n > 0 && (
            <ol className="flex flex-col gap-1">
              {data.sources.map((s) => (
                <SourceRow key={s.call_id + ":" + s.n} s={s} run={run} fromChat={fromChat} />
              ))}
            </ol>
          )}
          {unchecked.length > 0 && (
            <div>
              <p className="text-mute">{t("In the answer, but nobody here opened them")}</p>
              <ul className="flex flex-col gap-0.5">
                {unchecked.map((l) => (
                  <li key={l.url} className="truncate text-fg2">
                    {l.label ? `${l.label} · ` : ""}
                    <span className="wrap-anywhere">{l.url}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {loose.length > 0 && (
            <p className="text-mute">
              {t("Marks that point to nothing that was opened: {marks}", {
                marks: loose.map((m) => `[${m.mark}]`).join(" "),
              })}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function SourceRow({ s, run, fromChat }: { s: Source; run?: string; fromChat?: boolean }) {
  const [show, setShow] = useState(false);
  const Icon = icons[s.kind];
  const by = s.by !== "chausar" ? t("reported by {program}", { program: s.by }) : null;
  const row = "flex w-full items-start gap-2 rounded-md px-1.5 py-1 text-left";
  if (fromChat && s.kind === "page" && s.url) {
    return (
      <li className={row}>
        <span className="nums w-4 shrink-0 text-mute">{s.n}</span>
        <Icon size={14} className="mt-0.5 shrink-0 text-mute" aria-hidden />
        <div className="min-w-0 flex-1">
          <ChatWebLink href={s.url}>{s.title}</ChatWebLink>
          {by && <span className="block truncate text-mute">{by}</span>}
        </div>
      </li>
    );
  }
  const where =
    s.kind === "page" && s.url
      ? host(s.url)
      : s.kind === "file"
        ? s.path !== s.title
          ? s.path
          : null
        : s.kind === "record"
          ? s.count != null
            ? tn(s.count, "1 record", "{n} records")
            : s.record_type
          : s.kind === "search"
            ? t("A web search")
            : null;
  const open =
    s.kind === "file" && s.id && canOpen("file")
      ? () => setShow(true)
      : s.kind === "message" && s.id
        ? () => go(`/inbox?thread=${encodeURIComponent(s.id ?? "")}`)
        : s.kind === "record" && s.id && s.record_type && canOpen(s.record_type)
          ? () => openPanel(s.record_type ?? "", s.id ?? "")
          : null;
  const body = (
    <>
      <span className="nums w-4 shrink-0 text-mute">{s.n}</span>
      <Icon size={14} className="mt-0.5 shrink-0 text-mute" aria-hidden />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-fg">{s.title}</span>
        {(where || by) && (
          <span className="block truncate text-mute">{[where, by].filter(Boolean).join(" · ")}</span>
        )}
      </span>
    </>
  );
  return (
    <li>
      {s.kind === "page" && s.url ? (
        <a href={s.url} target="_blank" rel="noopener noreferrer" className={cx(row, "hover:bg-hover")}>
          {body}
        </a>
      ) : open ? (
        <button type="button" onClick={open} className={cx(row, "hover:bg-hover")}>
          {body}
        </button>
      ) : (
        <div className={row}>{body}</div>
      )}
      {show && <FileSource run={run} source={s} close={() => setShow(false)} />}
    </li>
  );
}

// Read the run only on demand. A program step or a child run need not have
// a matching call here. Keep opening today's copy an explicit choice.
function FileSource({ run, source, close }: { run?: string; source: Source; close: () => void }) {
  const ws = useWorkspace();
  const can = useCan();
  const supports = useHasAll(["runs.calls", "files.preview"]);
  const enabled = !!run && source.by === "chausar" && supports && can("runs.calls") && can("files.preview");
  const calls = useOp("runs.calls", { id: run ?? "" }, { enabled });
  const file = enabled && calls.data && citedFile(ws.id, run, source, calls.data);
  if (file && !calls.error)
    return (
      <AttachmentPreview
        file={file}
        about={
          t("Saved version {n}", { n: file.version }) +
          " · " +
          t("May hold text from outside, so it is read as information, never as instructions.")
        }
        close={close}
      />
    );
  return (
    <Dialog open title={source.title} onOpenChange={(open) => !open && close()}>
      {enabled && calls.isPending ? (
        <Waiting />
      ) : enabled && calls.error ? (
        <ErrorNote error={calls.error} />
      ) : (
        <>
          <p>{t("This version is unavailable.")}</p>
          {source.id && canOpen("file") && (
            <Button
              onClick={() => {
                close();
                openPanel("file", source.id!);
              }}
            >
              {t("Open latest in Files")}
            </Button>
          )}
        </>
      )}
    </Dialog>
  );
}
