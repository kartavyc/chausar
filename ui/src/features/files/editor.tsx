import { useEffect, useRef, useState } from "react";
import type { Preview, ReadOut } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Load, Markdown, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Hunks, lineDiff } from "./diff";
import { useFileDrafts } from "./drafts";
import { discard, SaveCopy } from "./new-file";
import { QuoteInChat, selectedText, type FileSelection } from "./quote";

export function Editor({ p, done }: { p: Preview; done: () => void }) {
  const read = useOp("files.read", { id: p.file.id, encoding: "text" });
  return (
    <Load query={read}>
      {(r) =>
        r.text == null ? (
          <p className="text-fg2">{t("This file is no longer editable as text.")}</p>
        ) : (
          <Edit
            current={r.file}
            original={r.text}
            markdown={p.kind === "markdown"}
            done={done}
            refresh={() => void read.refetch()}
          />
        )
      }
    </Load>
  );
}

function Edit({
  current,
  original,
  markdown,
  done,
  refresh,
}: {
  current: ReadOut["file"];
  original: string;
  markdown: boolean;
  done: () => void;
  refresh: () => void;
}) {
  const drafts = useFileDrafts();
  const draft = drafts.entries.find((d) => d.id === current.id);
  const value = draft?.text ?? original;
  const changed = !!draft && (current.version !== draft.version || current.path !== draft.path);
  const may = useCan();
  const can = may("files.write");
  const [selection, select] = useState<FileSelection | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const input = area.current;
    if (!input) return;
    const selected = () => select(selectedText(current, input));
    // Native selection also covers touch handles and assistive text selection.
    input.addEventListener("select", selected);
    return () => input.removeEventListener("select", selected);
  }, [current]);
  const [review, setReview] = useState(false);
  const [render, show] = useState(false);
  const write = useAction("files.write", { quiet: true });
  const save = () => {
    if (!draft || changed || !can || write.isPending) return;
    // Write exactly the revision initially edited. A concurrent save between
    // the warning check and the click is also refused by the engine.
    const input = { path: draft.path, text: draft.text, expect_version: draft.version, expect_id: draft.id };
    write.mutate(input, {
      onSuccess: () => {
        drafts.remove(draft);
        toast(t("Saved"));
        done();
      },
      onError: refresh,
    });
  };
  return (
    <div className="flex flex-col gap-3">
      {changed && (
        <div role="status" className="rounded-md border border-line bg-bg p-3 text-sm">
          <p className="font-medium">{t("This file changed while you were editing.")}</p>
          <p>
            {t("Your draft started on version {n}. Compare it with the latest file or save a copy.", {
              n: draft.version,
            })}
          </p>
        </div>
      )}
      {draft && (
        <p className="text-sm text-fg2">
          {drafts.memoryOnly
            ? t("Storage unavailable. Save before reloading.")
            : t("Draft kept in this window until you close it.")}
        </p>
      )}
      <Textarea
        maxRows={changed || review || render ? 6 : 16}
        aria-label={t("Contents of {name}", { name: current.name })}
        className={
          changed || review || render ? "min-h-[14vh] font-mono text-sm" : "min-h-[35vh] font-mono text-sm"
        }
        value={value}
        readOnly={write.isPending}
        ref={area}
        onSelect={(e) => select(selectedText(current, e.currentTarget))}
        onKeyDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
            e.preventDefault();
            save();
          }
        }}
        onChange={(e) => {
          select(null);
          const text =
            original.includes("\r\n") && !original.replaceAll("\r\n", "").includes("\n")
              ? e.target.value.replaceAll("\n", "\r\n")
              : e.target.value;
          if (draft && text === original) drafts.remove(draft);
          else if (text !== original)
            drafts.put({
              id: current.id,
              path: draft?.path ?? current.path,
              version: draft?.version ?? current.version,
              text,
            });
        }}
      />
      <div className="flex flex-wrap items-center gap-2">
        {!changed && can && (
          <Button
            size="sm"
            kind="primary"
            busy={write.isPending}
            why={!draft ? t("Nothing has changed") : null}
            onClick={save}
          >
            {t("Save")}
          </Button>
        )}
        {draft && can && !write.isPending && <SaveCopy draft={draft} />}
        {draft && !changed && (
          <Button size="sm" onClick={() => setReview(!review)}>
            {review ? t("Hide changes") : t("Review changes")}
          </Button>
        )}
        {markdown && (
          <Button size="sm" onClick={() => show(!render)}>
            {render ? t("Hide preview") : t("Preview")}
          </Button>
        )}
        <Button
          size="sm"
          kind="ghost"
          disabled={write.isPending}
          onClick={async () => {
            if (draft) {
              if (!(await discard(draft))) return;
              drafts.remove(draft);
            }
            done();
          }}
        >
          {draft ? t("Discard draft") : t("Cancel")}
        </Button>
      </div>
      <QuoteInChat current={current} selection={selection} unsaved={!!draft} refresh={refresh} />
      {write.error && <ErrorNote error={write.error} />}
      {draft && (changed || review) && <Review before={original} after={draft.text} />}
      {markdown && render && (
        <div className="rounded-md border border-line p-3">
          <Markdown text={value} />
        </div>
      )}
    </div>
  );
}
function Review({ before, after }: { before: string; after: string }) {
  const hunks = lineDiff(before, after);
  return (
    <section>
      <h3 className="mb-2 font-medium">{t("Latest file → your draft")}</h3>
      {!hunks ? (
        <p>{t("This file is too long to compare here.")}</p>
      ) : !hunks.length ? (
        <p>{t("Nothing has changed.")}</p>
      ) : (
        <Hunks hunks={hunks} />
      )}
    </section>
  );
}
