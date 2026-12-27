import { FolderGit2, X } from "lucide-react";
import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, Field, IconButton, List, Load, Row, Section, Textarea, Time, toast } from "@/kit";
import { DiffView, parseDiff } from "./diff";

const kind = (code: string) =>
  code.includes("?") || code.includes("A")
    ? t("New")
    : code.includes("D")
      ? t("Removed")
      : code.includes("R")
        ? t("Renamed")
        : t("Changed");

/** What changed in a project folder, in plain words, and a way to save it with a sentence. Never sent anywhere. */
export function Changes({
  folder,
  openFile,
  open,
}: {
  folder: string;
  openFile: string | null;
  open: (v: string) => void;
}) {
  const topics = ["files"];
  const st = useOp("files.git_status", { path: folder }, { topics });
  const log = useOp("files.git_log", { path: folder }, { topics });
  const [note, setNote] = useState("");
  const save = useAction("files.git_commit", {
    onSuccess: () => {
      setNote("");
      void st.refetch();
      void log.refetch();
      toast(t("Saved on this computer. Nothing was sent anywhere."));
    },
  });
  return (
    <div className="flex flex-col gap-8">
      <Section title={t("Changed since the last save")}>
        <Load
          query={st}
          empty={<Empty icon={FolderGit2} title={t("Nothing has changed since the last save")} />}
          isEmpty={(s) => s.changes.length === 0}
        >
          {(s) => (
            <>
              <List>
                {s.changes.map((c) => (
                  <Row
                    key={c.path}
                    title={c.path}
                    sub={kind(c.code)}
                    selected={openFile === `file:${c.path}`}
                    onOpen={() => open(`file:${c.path}`)}
                  />
                ))}
              </List>
              <form
                className="mt-4 flex max-w-xl flex-col gap-3"
                onSubmit={(e) => {
                  e.preventDefault();
                  save.mutate({ path: folder, message: note, files: [] });
                }}
              >
                <Field
                  label={t("What changed, in a sentence")}
                  error={save.error?.message}
                  hint={tn(
                    s.changes.length,
                    "Saves 1 change on this computer. Nothing is sent anywhere.",
                    "Saves all {n} changes on this computer. Nothing is sent anywhere.",
                  )}
                >
                  <Textarea rows={2} value={note} onChange={(e) => setNote(e.target.value)} />
                </Field>
                <div>
                  <Button
                    kind="primary"
                    type="submit"
                    busy={save.isPending}
                    why={note.trim() ? null : t("Say what changed first")}
                  >
                    {t("Save these changes")}
                  </Button>
                </div>
              </form>
            </>
          )}
        </Load>
      </Section>
      <Section title={t("Earlier saves")}>
        <Load query={log} empty={<Empty title={t("Nothing saved yet")} />} isEmpty={(l) => l.length === 0}>
          {(l) => (
            <List>
              {l.map((c) => (
                <Row
                  key={c.hash}
                  title={c.summary}
                  sub={c.author}
                  selected={openFile === `save:${c.hash}`}
                  onOpen={() => open(`save:${c.hash}`)}
                  meta={<Time at={c.at} />}
                />
              ))}
            </List>
          )}
        </Load>
      </Section>
    </div>
  );
}

/** One changed file, or everything one earlier save changed. */
export function ChangeView({ folder, what, close }: { folder: string; what: string; close: () => void }) {
  const isSave = what.startsWith("save:");
  const arg = what.slice(what.indexOf(":") + 1);
  const topics = ["files"];
  const file = useOp("files.git_diff", { path: folder, file: arg, all: true }, { topics, enabled: !isSave });
  const saved = useOp("files.git_show", { path: folder, hash: arg }, { topics, enabled: isSave });
  const q = isSave ? saved : file;
  return (
    <div className="flex flex-col">
      <header className="flex items-center gap-1 border-b border-line px-4 py-2">
        <h2 className="min-w-0 flex-1 truncate font-semibold">
          {isSave ? t("What this save changed") : arg}
        </h2>
        <IconButton icon={X} label={t("Close")} onClick={close} />
      </header>
      <div className="p-4">
        <Load query={q}>
          {(raw) =>
            !isSave && !raw.trim() ? (
              <p className="text-fg2">
                {t("This file is new, so there is no earlier version to compare with.")}
              </p>
            ) : (
              <DiffView files={parseDiff(raw)} />
            )
          }
        </Load>
      </div>
    </div>
  );
}
