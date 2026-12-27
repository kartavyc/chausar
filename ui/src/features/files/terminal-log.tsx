import { RefreshCw, Search } from "lucide-react";
import { useEffect, useState } from "react";
import type { Terminal } from "@/contracts";
import { asError, useCall, useHas, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { CopyButton, Dialog, ErrorNote, IconButton, SearchField, Waiting } from "@/kit";
import { useCan } from "@/shell/role";

/** Read a bounded snapshot on demand. The results are plain text, never
 * interpreted as terminal input or retained in a shared query cache. */
export function ReadOutput({ session }: { session: Terminal }) {
  const [open, show] = useState(false);
  const can = useCan();
  const available = useHas("terminals.logs");
  if (!available || !can("terminals.logs")) return null;
  return (
    <>
      <IconButton icon={Search} label={t("Search output")} size="sm" onClick={() => show(true)} />
      {open && (
        <Dialog
          title={t("Output of {title}", { title: session.title })}
          open
          onOpenChange={show}
          width="lg"
          about={t("Most recent 512 KB. Refresh for new output.")}
        >
          <Output session={session} />
        </Dialog>
      )}
    </>
  );
}

const ansi = new RegExp(String.fromCharCode(27) + "\\[[0-?]*[ -/]*[@-~]", "g");
function Output({ session }: { session: Terminal }) {
  const [lines, setLines] = useState<string[]>();
  const [failure, fail] = useState<EngineError>();
  const [attempt, refresh] = useState(0);
  const [query, search] = useState("");
  const call = useCall();
  function reload() {
    fail(undefined);
    setLines(undefined);
    refresh((n) => n + 1);
  }
  useEffect(() => {
    const ctl = new AbortController();
    void call("terminals.logs", { id: session.id, tail: 512 * 1024 }, ctl.signal).then(
      (out) => {
        if (!ctl.signal.aborted) setLines(out ? out.replace(ansi, "").split(/\r\n?|\n/) : []);
      },
      (e) => {
        if (!ctl.signal.aborted) fail(asError(e));
      },
    );
    return () => ctl.abort();
  }, [call, attempt, session.id]);
  const find = query.toLocaleLowerCase();
  const text = (find ? lines?.filter((line) => line.toLocaleLowerCase().includes(find)) : lines)?.join("\n");
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {session.kind === "process" && (
        <div className="flex items-start gap-2">
          <code className="min-w-0 flex-1 whitespace-pre-wrap break-words text-sm">{session.command}</code>
          <CopyButton text={session.command} label={t("Copy command")} />
        </div>
      )}
      <div className="flex items-center gap-1">
        <SearchField
          className="flex-1"
          placeholder={t("Filter output lines")}
          value={query}
          onChange={search}
        />
        <IconButton
          icon={RefreshCw}
          size="sm"
          label={t("Refresh")}
          onClick={reload}
          disabled={!lines && !failure}
        />
        {text && <CopyButton text={text} label={t("Copy visible lines")} />}
      </div>
      {failure ? (
        <ErrorNote error={failure} onRetry={reload} />
      ) : !lines ? (
        <Waiting />
      ) : text ? (
        <pre
          className="max-h-[50vh] overflow-auto whitespace-pre-wrap break-words rounded-md border border-line bg-bg p-3 font-mono text-sm"
          tabIndex={0}
        >
          {text}
        </pre>
      ) : (
        <p className="text-sm text-fg2">{find ? t("No matching lines.") : t("No output yet.")}</p>
      )}
    </div>
  );
}
