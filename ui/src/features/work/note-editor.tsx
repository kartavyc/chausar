import { Download, LockKeyhole, Trash2 } from "lucide-react";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { t, tn } from "@/i18n";
import { Button, Dialog, Field, Input, Textarea, confirm } from "@/kit";
import {
  type Shelf,
  localFailure,
  privateWords,
  type Content,
  type Note,
  backup,
  bodySize,
  maxBytes,
  maxNotes,
  restore,
  saveText,
  sensitive,
  titleSize,
  valid,
} from "./notebook";

export function EditNote({
  shelf,
  note,
  close,
  saved,
}: {
  shelf: Shelf;
  note?: Note;
  close: () => void;
  saved: (n: Note) => void;
}) {
  const [title, name] = useState(note?.title ?? "");
  const [text, write] = useState(note?.text ?? "");
  const [error, fail] = useState("");
  const [busy, setBusy] = useState(false);
  const dirty = title !== (note?.title ?? "") || text !== (note?.text ?? "");
  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = true;
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);
  const cancel = async () => {
    if (busy) return;
    if (
      !dirty ||
      (await confirm({
        title: t("Discard these edits?"),
        about: t("Only saved changes stay on this device."),
        action: t("Discard"),
        danger: true,
      }))
    )
      close();
  };
  const content: Content = { title: title.trim(), text, state: note?.state ?? "open" };
  const problem = sensitive(title + "\n" + text)
    ? t("Remove passwords, keys or codes before saving.")
    : content.title && !valid(content)
      ? t("Remove hidden direction marks and check the length.")
      : undefined;
  const validNote = dirty && valid(content);
  const save = async () => {
    if (!validNote || busy) return;
    const next: Note = { ...note, ...content, modified: Date.now(), id: note?.id ?? crypto.randomUUID() };
    setBusy(true);
    try {
      await shelf.change([next, ...shelf.book.notes.filter((n) => n.id !== next.id)]);
      saved(next);
      close();
    } catch (e) {
      fail(localFailure(e));
      setBusy(false);
    }
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (
      (e.metaKey || e.ctrlKey) &&
      !e.nativeEvent.isComposing &&
      (e.key === "Enter" || e.key.toLowerCase() === "s")
    ) {
      e.preventDefault();
      if (!e.repeat) void save();
    }
  };
  return (
    <Dialog
      open
      title={note ? t("Edit note") : t("New note")}
      onOpenChange={(v) => !v && void cancel()}
      about={privateWords()}
      actions={
        <>
          <Button disabled={busy} onClick={() => void cancel()}>
            {t("Cancel")}
          </Button>
          <Button busy={busy} kind="primary" disabled={!validNote} onClick={() => void save()}>
            {t("Save note")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label={t("Note title")}>
          <Input
            value={title}
            autoFocus
            autoComplete="off"
            onKeyDown={onKeyDown}
            spellCheck={false}
            disabled={busy}
            maxLength={titleSize}
            onChange={(e) => name(e.target.value)}
          />
        </Field>
        <Field label={t("Note details")} optional hint={t("Save with ⌘ Enter or Ctrl Enter.")}>
          <Textarea
            className="min-h-36"
            disabled={busy}
            value={text}
            autoComplete="off"
            onKeyDown={onKeyDown}
            spellCheck={false}
            maxLength={bodySize}
            onChange={(e) => write(e.target.value)}
          />
        </Field>
        {(error || problem) && (
          <p role="alert" className="text-sm text-fail">
            {problem ?? error}
          </p>
        )}
      </div>
    </Dialog>
  );
}

export function NoteData({
  shelf,
  selected,
  close,
  reset,
}: {
  shelf: Shelf;
  selected?: Note;
  close: () => void;
  reset: () => void;
}) {
  const choose = useRef<HTMLInputElement>(null);
  const [incoming, preview] = useState<Content[]>();
  const [error, fail] = useState("");
  const [busy, setBusy] = useState(false);
  const { notes } = shelf.book;
  const replace = async (items: Note[]) => {
    setBusy(true);
    try {
      await shelf.change(items);
      reset();
      close();
    } catch (e) {
      fail(localFailure(e));
      setBusy(false);
    }
  };
  const clear = async () => {
    if (
      !(await confirm({
        title: t("Clear all my notes here?"),
        about: t(
          "This permanently clears this login’s notes for this workspace on this device. It cannot remove downloads or shared tasks.",
        ),
        action: t("Clear my notes"),
        danger: true,
      }))
    )
      return;
    await replace([]);
  };
  const read = async (file: File) => {
    setBusy(true);
    fail("");
    preview(undefined);
    try {
      const data = file.size <= maxBytes ? restore(await file.text(), notes) : null;
      if (!data) fail(t("Choose a valid notes backup under 8 MB without passwords or keys."));
      else if (!data.length) fail(t("All these notes are already here."));
      else if (data.length + notes.length > maxNotes)
        fail(t("This backup won’t fit. Keep up to 200 notes here."));
      else preview(data);
    } catch {
      fail(t("Could not open the selected file."));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(v) => !v && !busy && close()}
      title={t("Manage notes")}
      about={t("Downloads are readable by anyone with the file. Store them somewhere safe.")}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Close")}
          </Button>
          {incoming && (
            <Button
              busy={busy}
              kind="primary"
              onClick={() =>
                void replace([
                  ...incoming.map((c) => ({ ...c, id: crypto.randomUUID(), modified: Date.now() })),
                  ...notes,
                ])
              }
            >
              {t("Import notes")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap gap-2">
          {selected && (
            <Button
              icon={Download}
              disabled={busy}
              onClick={() => saveText("note.txt", selected.title + "\n\n" + selected.text)}
            >
              {t("Download this note")}
            </Button>
          )}
          <Button
            icon={Download}
            disabled={busy || !notes.length}
            onClick={() => saveText("chausar-notes.json", backup(notes))}
          >
            {t("Back up my notes")}
          </Button>
        </div>
        <div className="space-y-2 border-t border-line pt-4">
          <p className="text-sm text-fg2">
            {t(
              "Import adds new notes. Existing notes stay unchanged. Copies carry no task links and never create tasks.",
            )}
          </p>
          <input
            type="file"
            className="hidden"
            accept=".json,application/json"
            ref={choose}
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) void read(file);
            }}
          />
          <Button disabled={busy} onClick={() => choose.current?.click()}>
            {t("Choose backup")}
          </Button>
          {incoming && (
            <section className="rounded-lg bg-inner p-3">
              <h3 className="font-semibold">{tn(incoming.length, "1 new note", "{n} new notes")}</h3>
              <ul className="mt-2 max-h-36 overflow-y-auto">
                {incoming.map((n, i) => (
                  <li key={i} className="truncate text-sm">
                    {n.title}
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
        {error && (
          <p role="alert" className="text-sm text-fail">
            {error}
          </p>
        )}
        <div className="space-y-3 border-t border-line pt-4">
          <p className="flex gap-2 text-sm text-fg2">
            <LockKeyhole aria-hidden size={16} className="shrink-0" />
            {t(
              "Back up or clear your notes before signing out. A new pairing cannot open them. Clearing app data can erase them.",
            )}
          </p>
          <Button icon={Trash2} disabled={busy || !notes.length} onClick={() => void clear()}>
            {t("Clear my notes")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
