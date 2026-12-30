import { useLayoutEffect, useRef, useState } from "react";
import type { MailChoice, MailEditor, UnfinishedReply } from "@/contracts";
import { useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, clock, date, confirm } from "@/kit";

export type LocalChoices = {
  editor: MailEditor;
  version: string;
  reply?: UnfinishedReply;
  stale: boolean;
  select: (editor: MailEditor, version: string, saved: UnfinishedReply, restored: boolean) => void;
  check: () => void;
  removed: () => void;
};

function title(row: MailChoice) {
  return row.name ?? t("Unnamed draft");
}

function Preview({ row }: { row: MailChoice }) {
  return (
    <span className="block min-w-0 text-sm wrap-anywhere">
      <bdi className="font-medium text-fg">{title(row)}</bdi>
      <span className="block text-xs text-fg2">
        <time dateTime={new Date(row.updated_at).toISOString()}>
          {date(row.updated_at)} · {clock(row.updated_at)}
        </time>
        {row.has_cc && <> · {t("Cc")}</>}
        {row.files > 0 && <> · {t("Files · {n}", { n: row.files })}</>}
      </span>
      <span className="line-clamp-2 whitespace-pre-wrap text-fg2" dir="auto">
        {row.preview.trim() || t("No text yet")}
      </span>
    </span>
  );
}

// The parent keys this control to the exact open edit. A late response
// cannot bring its recipients or file choices into another composition.
export function LocalDrafts({
  choices,
  disabled,
  name,
  focus,
}: {
  choices?: LocalChoices;
  disabled: boolean;
  name?: string;
  focus: () => void;
}) {
  const call = useCall();
  const [open, show] = useState(false);
  const [rows, list] = useState<MailChoice[]>([]);
  const [input, change] = useState("");
  const [busy, wait] = useState(false);
  const [failed, fail] = useState(false);
  const current = useRef<AbortController>(undefined);
  const opener = useRef<HTMLButtonElement>(null);
  const continuing = useRef(false);
  useLayoutEffect(
    () => () => {
      current.current?.abort();
      current.current = undefined;
    },
    [call],
  );

  async function run(action: (choices: LocalChoices, signal: AbortSignal) => Promise<void>) {
    if (!choices || current.current || disabled) return;
    const controller = new AbortController();
    current.current = controller;
    wait(true);
    try {
      await action(choices, controller.signal);
    } catch {
      if (!controller.signal.aborted) fail(true);
    } finally {
      if (current.current === controller) {
        current.current = undefined;
        wait(false);
      }
    }
  }

  const inspect = () => {
    continuing.current = false;
    show(true);
    fail(false);
    change("");
    list([]);
    void run(async ({ editor, version }, signal) => {
      const result = await call("inbox.mail_recovery", editor, signal);
      if (signal.aborted) return;
      if (result.version !== version) return fail(true);
      list(result.choices ?? []);
    });
  };
  const select = (row: MailChoice) =>
    run(async ({ editor, select }, signal) => {
      const target = { ...editor, local_id: row.local_id };
      const result = await call("inbox.mail_recovery", target, signal);
      if (signal.aborted) return;
      if (!result.reply || row.version !== result.version) return fail(true);
      continuing.current = true;
      select(target, result.version, result.reply, true);
      show(false);
    });

  const label = input.trim();
  const active = (row: MailChoice) => (row.local_id ?? null) === (choices?.editor.local_id ?? null);
  const matches = (row: MailChoice) => title(row).toLowerCase() === label.toLowerCase();
  const canRename = !!choices?.reply && !choices.stale;
  const duplicate = rows.some((row) => matches(row) && (!canRename || !active(row)));
  const full = rows.filter((row) => row.local_id).length >= 20;
  const invalid = !label || duplicate || /[\p{Cc}\p{Bidi_Control}]/u.test(label);
  const canCopyText =
    canRename &&
    !!choices?.reply?.text.trim() &&
    !!(
      choices.reply.files?.length ||
      choices.reply.cc ||
      choices.reply.parent ||
      choices.reply.subject != null
    );
  const save = (action: "rename" | "new" | "copy") =>
    run(async ({ editor, version, reply, select }, signal) => {
      const source = version;
      const create = action !== "rename";
      const target = { ...editor };
      if (create) {
        target.local_id = crypto.randomUUID().replaceAll("-", "");
        const fresh = await call("inbox.mail_recovery", target, signal);
        if (signal.aborted) return;
        if (fresh.reply) return fail(true);
        version = fresh.version;
      }
      const saved = {
        ...(create || !reply
          ? { text: action === "copy" && reply ? reply.text : "", revision: editor.reply_revision }
          : reply),
        key: crypto.randomUUID(),
        name: label,
      };
      const result = await call(
        "inbox.keep_mail_reply",
        {
          editor: target,
          version,
          reply: saved,
          ...(action === "copy" && { copy_text_from: source }),
        },
        signal,
      );
      if (signal.aborted) return;
      continuing.current = true;
      select(target, result.version, saved, false);
      show(false);
    });

  const discard = (row: MailChoice) =>
    run(async ({ editor, removed }, signal) => {
      const yes = await confirm({
        title: t("Discard this local draft?"),
        about: <Preview row={row} />,
        action: t("Discard local draft"),
        danger: true,
      });
      if (!yes || signal.aborted) return;
      await call(
        "inbox.keep_mail_reply",
        {
          editor: { ...editor, local_id: row.local_id },
          version: row.version,
        },
        signal,
      );
      if (signal.aborted) return;
      if (active(row)) {
        removed();
        show(false);
      } else list(rows.filter((item) => item !== row));
    });

  return (
    <>
      <Button
        ref={opener}
        kind="ghost"
        size="sm"
        aria-haspopup="dialog"
        disabled={disabled || !choices}
        className="max-w-full"
        onClick={inspect}
      >
        {t("Local drafts")}
        {name && <bdi className="max-w-32 truncate font-normal">{name}</bdi>}
      </Button>
      {open && choices && (
        <Dialog
          open
          title={t("Local drafts")}
          returnTo={opener}
          onCloseAutoFocus={(event) => {
            if (continuing.current) {
              event.preventDefault();
              focus();
            }
          }}
          onOpenChange={(next) => {
            if (!busy) show(next);
          }}
          about={t(
            "Only on this computer. Switching keeps the other drafts and leaves your mailbox unchanged.",
          )}
        >
          <div className="flex min-w-0 flex-col gap-3">
            {failed ? (
              <div role="alert" className="space-y-2 text-sm">
                <p>{t("Could not confirm this draft. Check again before making another change.")}</p>
                <Button
                  onClick={() => {
                    show(false);
                    choices.check();
                  }}
                >
                  {t("Check again")}
                </Button>
              </div>
            ) : (
              <>
                <Field
                  label={t("Draft name")}
                  error={duplicate ? t("Choose a different draft name for this conversation.") : undefined}
                >
                  <Input
                    autoComplete="off"
                    maxLength={60}
                    value={input}
                    disabled={busy}
                    onChange={(e) => change(e.target.value)}
                  />
                </Field>
                <div className="flex flex-wrap gap-2">
                  {canRename && (
                    <Button disabled={busy || invalid || label === name} onClick={() => void save("rename")}>
                      {t("Save name")}
                    </Button>
                  )}
                  <Button
                    kind="primary"
                    disabled={busy || invalid || full || rows.some(matches)}
                    onClick={() => void save("new")}
                  >
                    {t("New draft")}
                  </Button>
                </div>
                {canCopyText && (
                  <div className="space-y-1">
                    <p className="text-sm text-fg2">
                      {t(
                        "Give the copy a new name. It will keep only the message text. The original draft and its files stay unchanged.",
                      )}
                    </p>
                    <Button
                      disabled={busy || invalid || full || rows.some(matches)}
                      onClick={() => void save("copy")}
                    >
                      {t("Copy text only")}
                    </Button>
                  </div>
                )}
                {full && <p className="text-sm">{t("Discard a local draft before creating another one.")}</p>}
                {busy && (
                  <p role="status" className="text-sm">
                    {t("Checking local drafts…")}
                  </p>
                )}
                <ul className="divide-y divide-line">
                  {rows.map((row) => (
                    <li key={row.version} className="flex min-w-0 flex-wrap items-center gap-2 py-3">
                      <div className="min-w-0 flex-1 basis-48">
                        <Preview row={row} />
                      </div>
                      <div className="flex flex-wrap items-center gap-1">
                        {active(row) ? (
                          <span className="text-xs text-fg2">{t("Current draft")}</span>
                        ) : (
                          <Button
                            size="sm"
                            disabled={busy}
                            aria-label={t("Continue {name}", { name: title(row) })}
                            onClick={() => void select(row)}
                          >
                            {t("Continue")}
                          </Button>
                        )}
                        <Button
                          size="sm"
                          kind="ghost"
                          disabled={busy}
                          aria-label={t("Discard {name}", { name: title(row) })}
                          onClick={() => void discard(row)}
                        >
                          {t("Discard")}
                        </Button>
                      </div>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
