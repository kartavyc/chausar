import { useEffect, useState } from "react";
import { ArrowLeft, ArrowRight, Check, Clock3, LockKeyhole, NotebookPen, Plus, Trash2 } from "lucide-react";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  CopyButton,
  ErrorNote,
  Page,
  SearchField,
  Segmented,
  Time,
  Waiting,
  confirm,
  cx,
} from "@/kit";
import { useNarrow } from "@/shell/layout";
import {
  localFailure,
  Changed,
  type Book,
  type Note,
  type State,
  maxNotes,
  notebookKey,
  readBook,
  replaceBook,
} from "./notebook";
import { EditNote, NoteData } from "./note-editor";
import { HandoffNote } from "./note-handoff";
import { ScratchpadButton } from "./scratchpad";

export default function MyNotes() {
  const workspace = useWorkspace();
  const server = useCurrentServer();
  const me = useOp("people.me", {});
  const scope = notebookKey(server.url, workspace.id, me.data);
  const up = { to: "/work", label: t("Work") };
  if (!scope || me.error)
    return (
      <Page title={t("My notes")} up={up}>
        {me.error ? (
          <ErrorNote error={me.error} onRetry={() => void me.refetch()} />
        ) : me.isPending ? (
          <Waiting />
        ) : (
          <p>{t("Sign in on a paired device to use notes.")}</p>
        )}
      </Page>
    );
  return <Notebook key={scope} scope={scope} />;
}

const labels = () => ({ open: t("To do"), later: t("Later"), done: t("Done") });
function Notebook({ scope }: { scope: string }) {
  const [book, setBook] = useState<Book>();
  const [error, fail] = useState("");
  const [load, retry] = useState(0);
  const [filter, setFilter] = useState<State>("open");
  const [query, find] = useState("");
  const [selected, select] = useState<string>();
  const [edit, openEdit] = useState<Note | "new">();
  const [data, openData] = useState(false);
  const narrow = useNarrow();
  const workspace = useWorkspace();
  const [busy, setBusy] = useState(false);
  const names = labels();
  useEffect(() => {
    let active = true;
    readBook(scope).then(
      (b) => {
        if (active) {
          setBook(b);
          fail("");
        }
      },
      () => {
        if (active) fail(t("Could not open notes. Allow storage on this device and try again."));
      },
    );
    return () => {
      active = false;
    };
  }, [scope, load]);
  const needle = query.toLocaleLowerCase().trim();
  const items = book?.notes ?? [];
  const list = items.filter(
    (n) => n.state === filter && (!needle || (n.title + "\n" + n.text).toLocaleLowerCase().includes(needle)),
  );
  // Never reveal a different body after search, deletion or changing tabs.
  const note = list.find((n) => n.id === selected);
  const full = items.length >= maxNotes;
  const change = async (notes: Note[]) => {
    if (!book) throw new Changed();
    const next = await replaceBook(scope, book, notes);
    setBook(next);
    fail("");
    return next;
  };
  const shelf = book ? { scope, book, change, accept: setBook } : undefined;
  const update = async (n: Note, state?: State) => {
    if (
      !state &&
      !(await confirm({
        title: t("Delete this note?"),
        about: t(
          "This removes the local note permanently. Downloads and any shared tasks stay where they are.",
        ),
        action: t("Delete"),
        danger: true,
      }))
    )
      return;
    setBusy(true);
    try {
      const others = items.filter((x) => x.id !== n.id);
      await change(state ? [{ ...n, state, modified: Date.now() }, ...others] : others);
      if (state) setFilter(state);
      else select(undefined);
    } catch (e) {
      fail(localFailure(e));
    } finally {
      setBusy(false);
    }
  };
  const back = () => select(undefined);
  return (
    <Page
      title={t("My notes")}
      up={{ to: "/work", label: t("Work") }}
      width="wide"
      actions={
        shelf && (
          <>
            <Button kind="ghost" size="sm" onClick={() => openData(true)}>
              {t("Manage notes")}
            </Button>
            <Button
              icon={Plus}
              kind="primary"
              size="sm"
              disabled={busy || full}
              onClick={() => openEdit("new")}
            >
              {t("New note")}
            </Button>
          </>
        )
      }
    >
      <div className="mb-5 flex flex-wrap items-start justify-end gap-2">
        <div className="flex min-w-0 flex-[1_1_24rem] items-start gap-3 rounded-xl bg-inner px-4 py-3 text-sm text-fg2">
          <LockKeyhole size={17} className="mt-0.5 shrink-0" aria-hidden />
          <div className="min-w-0 space-y-1">
            <p className="font-semibold text-fg wrap-anywhere">
              {t("On this device")} · {workspace.name}
            </p>
            <p>
              {t(
                "These notes stay out of chat, agents and workspace backups. Anyone using this computer profile may be able to read them.",
              )}
            </p>
          </div>
        </div>
        <ScratchpadButton scope="private" />
      </div>
      {error && (
        <div role="alert" className="mb-4 text-fail">
          {error}{" "}
          <Button
            size="sm"
            onClick={() => {
              back();
              retry((v) => v + 1);
            }}
          >
            {t("Reload")}
          </Button>
        </div>
      )}
      {full && <p role="status">{t("This notebook is full. Export and remove older notes to make room.")}</p>}
      {!shelf ? (
        !error && <Waiting />
      ) : (
        <div className="grid min-w-0 grid-cols-[minmax(15rem,31%)_minmax(0,1fr)] gap-6 narrow:grid-cols-1">
          {(!narrow || !note) && (
            <aside className="min-w-0 space-y-3" aria-label={t("Saved notes")}>
              <SearchField
                value={query}
                onChange={(v) => {
                  find(v);
                  back();
                }}
                placeholder={t("Search these notes")}
                autoComplete="off"
                spellCheck={false}
              />
              <Segmented<State>
                className="w-full"
                label={t("Note status")}
                value={filter}
                onChange={(state) => {
                  setFilter(state);
                  back();
                }}
                options={(["open", "later", "done"] as const).map((value) => ({
                  value,
                  label: names[value] + " · " + items.filter((n) => n.state === value).length,
                }))}
              />
              {list.length > 0 ? (
                <ul className="max-h-[60dvh] space-y-1 overflow-y-auto p-0.5 narrow:max-h-none">
                  {list.map((n) => (
                    <li key={n.id}>
                      <button
                        type="button"
                        onClick={() => select(n.id)}
                        aria-current={n === note || undefined}
                        className={cx(
                          "flex w-full items-center gap-2 rounded-lg px-3 py-3 text-left hover:bg-inner transition-none",
                          n === note && "bg-inner ring-1 ring-inset ring-accent-text",
                        )}
                      >
                        <span className="min-w-0 flex-1">
                          <span className="block truncate font-medium" title={n.title}>
                            {n.title}
                          </span>
                          <span className="inline-flex items-center gap-1.5 text-sm text-mute">
                            <Time at={n.modified} />
                            {n.shared && <ArrowRight aria-label={t("Task handoff")} size={13} />}
                          </span>
                        </span>
                        {n === note && <Check className="text-accent-text shrink-0" size={16} aria-hidden />}
                        {narrow && <ArrowRight className="shrink-0 text-mute" size={16} aria-hidden />}
                      </button>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="px-1 text-sm text-fg2">
                  {needle ? t("No matching notes here.") : t("No notes in this list.")}
                </p>
              )}
            </aside>
          )}
          {(note || !narrow || !items.length) && (
            <div className="min-w-0">
              {note ? (
                <article className="rounded-xl border border-line p-5 narrow:p-4" key={note.id}>
                  {narrow && (
                    <Button className="mb-3" kind="ghost" size="sm" icon={ArrowLeft} onClick={back}>
                      {t("All notes")}
                    </Button>
                  )}
                  <div className="mb-4 flex flex-wrap items-center gap-2 text-sm text-fg2">
                    <Clock3 size={14} aria-hidden />
                    <Time at={note.modified} />
                    <span>· {names[note.state]}</span>
                    <Button className="ml-auto" size="sm" disabled={busy} onClick={() => openEdit(note)}>
                      {t("Edit")}
                    </Button>
                    <CopyButton
                      label={t("Copy note text")}
                      text={[note.title, note.text].filter(Boolean).join("\n\n")}
                    />
                  </div>
                  <h2 className="text-2xl font-semibold tracking-tight wrap-anywhere">{note.title}</h2>
                  <p className="mt-4 min-h-24 whitespace-pre-wrap wrap-anywhere text-read leading-relaxed">
                    {note.text}
                  </p>
                  <div className="mt-5 flex flex-wrap items-center gap-2 border-t border-line pt-4">
                    {note.state !== "done" && (
                      <Button size="sm" disabled={busy} onClick={() => void update(note, "done")}>
                        {t("Mark done")}
                      </Button>
                    )}
                    <Button
                      size="sm"
                      disabled={busy}
                      onClick={() => void update(note, note.state === "open" ? "later" : "open")}
                    >
                      {note.state === "open" ? t("Save for later") : t("Reopen")}
                    </Button>
                    <Button
                      size="sm"
                      className="ml-auto"
                      kind="ghost"
                      icon={Trash2}
                      disabled={busy}
                      onClick={() => void update(note)}
                    >
                      {t("Delete")}
                    </Button>
                  </div>
                  <HandoffNote shelf={shelf} note={note} />
                </article>
              ) : (
                <div className="rounded-xl border border-line p-6">
                  <NotebookPen size={26} aria-hidden className="mb-3 text-accent-text" />
                  <h2 className="text-xl font-semibold">
                    {!items.length ? t("Keep a promise in sight") : t("Choose a note")}
                  </h2>
                  <p className="mt-2 max-w-prose leading-relaxed text-fg2">
                    {!items.length
                      ? t(
                          "Jot down a client request or a next step. Later you can share just the part you want turned into a task.",
                        )
                      : t("Open a note to edit it, move it to later or make a task for the workspace.")}
                  </p>
                  {(!items.length || !list.length) && !full && (
                    <Button className="mt-4" onClick={() => openEdit("new")}>
                      {t("Write a note")}
                    </Button>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      )}
      {shelf && edit && (
        <EditNote
          shelf={shelf}
          note={edit === "new" ? undefined : edit}
          close={() => openEdit(undefined)}
          saved={(n) => {
            find("");
            setFilter(n.state);
            select(n.id);
          }}
        />
      )}
      {shelf && data && (
        <NoteData
          shelf={shelf}
          selected={note}
          close={() => openData(false)}
          reset={() => {
            find("");
            back();
            setFilter("open");
          }}
        />
      )}
    </Page>
  );
}
