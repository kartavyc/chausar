import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, SendInput } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useWorkspace, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Textarea } from "@/kit";
import { go } from "@/shell/router";
import { VoiceLine } from "@/features/chat/talk";
import { appendWords, MailDictation, useDraftVoice } from "./dictation";
import { Attach, FileList, selections, useSelection, type Picked } from "./files";
import { copyWarning } from "./copies";
import { mailChannel } from "./check-sent";

export function draftSenders(rows: Connection[], ws: string) {
  return rows.filter(
    (c) =>
      c.workspace_id === ws &&
      mailChannel(c.connector) &&
      c.state === "ready" &&
      c.account?.id.trim() &&
      c.account.email?.trim() &&
      !c.orphaned &&
      !c.belongs_to,
  );
}

// A reconnect may keep both the address and the local id. A stale choice
// becomes unavailable instead of silently picking another mailbox.
export function senderRevision(c: Connection) {
  return JSON.stringify([c.workspace_id, c.id, c.connector, c.account, c.updated_at, c.config]);
}

export function NewEmail({ close }: { close?: () => void }) {
  const [open, show] = useState(false);
  const can = useHasAll(["inbox.draft", "inbox.thread", "connections.list"]);
  const workspace = useWorkspace().id;
  const accounts = useOp("connections.list", {}, { enabled: can, topics: ["connections"] });
  const choices = draftSenders(accounts.error ? [] : (accounts.data ?? []), workspace);
  if (!can || (!open && !choices.length)) return null;
  return (
    <>
      <Button size="sm" onClick={() => show(true)}>
        {t("New email draft")}
      </Button>
      {open && (
        <Draft
          key={workspace}
          choices={choices}
          close={() => show(false)}
          review={(thread) => {
            show(false);
            close?.();
            go("/inbox?t=" + encodeURIComponent(thread));
          }}
        />
      )}
    </>
  );
}

function Draft({
  choices,
  close,
  review,
}: {
  choices: Connection[];
  close: () => void;
  review: (thread: string) => void;
}) {
  const call = useCall();
  // null means a previously chosen mailbox needs a fresh choice.
  const [selected, choose] = useState<string | null>();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const [to, setTo] = useState("");
  const [cc, setCc] = useState<string>();
  const [files, setFiles] = useState<Picked[]>([]);
  const host = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const [subject, setSubject] = useState("");
  const [text, write] = useState("");
  const pending = useRef<AbortController | null>(null);
  const last = useRef<SendInput | null>(null);
  const sender = choices.find((c) => senderRevision(c) === selected);
  // Losing and regaining the same alias must not revive an earlier choice
  // or a dictation recorded for that mailbox.
  if (selected && !sender) choose(null);
  const canCopy = sender?.connector === "mail" && !host.error && host.data?.host_owner === true;
  const addresses = cc?.trim() ?? "";
  const copying = !!addresses;
  const selection = useSelection(files, canCopy && copying);
  const warning =
    copyWarning(to, addresses) ??
    ((copying && !canCopy) || (files.length > 0 && !copying)
      ? t("Choose an IMAP mailbox and add Cc, or remove the copies and files.")
      : undefined);
  const blocked = !!warning || !!selection.blocked;
  const { voice, listening, allowed } = useDraftVoice(
    selected !== undefined && !sender ? null : JSON.stringify([selected, to, cc]),
    (words) => write((body) => appendWords(body, words)),
  );
  useLayoutEffect(
    () => () => {
      pending.current?.abort();
    },
    [call],
  );

  async function save() {
    if (pending.current || blocked || listening || !sender?.account || !to.trim() || !text.trim()) return;
    const request = new AbortController();
    pending.current = request;
    fail(undefined);
    wait(true);
    try {
      const original = sender.account.id;
      const input = {
        channel: sender.connector,
        from: { connection_id: sender.id, account_id: original },
        to: to.trim(),
        ...(copying && { owner_cc: { addresses, mailbox_updated_at: sender.updated_at } }),
        ...selections(files),
        subject: subject.trim(),
        text,
        key: last.current?.key ?? crypto.randomUUID(),
      };
      if (last.current && JSON.stringify(input) !== JSON.stringify(last.current))
        input.key = crypto.randomUUID();
      last.current = input;
      const draft = await call("inbox.draft", input, request.signal);
      if (!request.signal.aborted) review(draft.thread_id);
    } catch (e) {
      if (!request.signal.aborted) fail(asError(e));
    } finally {
      pending.current = null;
      if (!request.signal.aborted) wait(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !pending.current) close();
      }}
      title={t("New email draft")}
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label={t("Sending mailbox")}>
          <Select
            label={t("Sending mailbox")}
            disabled={busy}
            value={sender?.id ?? ""}
            placeholder={t("Choose a mailbox")}
            options={choices.map((c) => {
              const address = c.account!.email!;
              const duplicate = choices.some(
                (other) => other.id !== c.id && other.account!.email!.toLowerCase() === address.toLowerCase(),
              );
              return {
                value: c.id,
                label: duplicate ? address + " · " + c.label + " · " + c.id.slice(-6) : address,
              };
            })}
            onChange={(id) => {
              const row = choices.find((c) => c.id === id);
              choose(row && senderRevision(row));
            }}
          />
        </Field>
        {!sender && selected !== undefined && (
          <p role="alert" className="text-sm text-wait-strong">
            {t("The mailbox changed. Choose the sender again.")}
          </p>
        )}
        <div className="flex items-end gap-2">
          <div className="min-w-0 flex-1">
            <Field label={t("Recipient")}>
              <Input
                type="email"
                required
                autoComplete="off"
                disabled={busy}
                value={to}
                onChange={(e) => setTo(e.target.value)}
              />
            </Field>
          </div>
          {canCopy && cc === undefined && (
            <Button kind="ghost" disabled={busy} onClick={() => setCc("")}>
              {t("Add Cc")}
            </Button>
          )}
        </div>
        {cc !== undefined && (canCopy || copying || files.length > 0) && (
          <Field
            label={t("Cc")}
            error={warning}
            hint={t("Separate addresses with commas. Everyone will see all addresses.")}
          >
            <Input
              inputMode="email"
              autoComplete="off"
              autoFocus
              disabled={busy}
              value={cc}
              onChange={(e) => setCc(e.target.value)}
            />
          </Field>
        )}
        <Field label={t("Subject")}>
          <Input disabled={busy} value={subject} onChange={(e) => setSubject(e.target.value)} />
        </Field>
        <Field label={t("Message")}>
          <Textarea required rows={6} disabled={busy} value={text} onChange={(e) => write(e.target.value)} />
        </Field>
        <div className="flex flex-wrap items-center gap-2">
          {copying && canCopy && (
            <Attach
              selection={selection}
              recipient={[to.trim(), cc].join(", ")}
              disabled={busy || !!warning || !to.trim()}
              add={(file) => setFiles((all) => [...all, file])}
            />
          )}
          {allowed && <MailDictation voice={voice} disabled={busy} />}
          <p className="min-w-0 flex-1 text-sm text-fg2">
            {t("Save this draft in Inbox for review. Nothing will be sent.")}
          </p>
        </div>
        <FileList
          review
          selection={selection}
          disabled={busy}
          remove={(pin) => setFiles((all) => all.filter((file) => file.id !== pin.id))}
        />
        {allowed && <VoiceLine v={voice} />}
        {error && <ErrorNote error={error} />}
        <div className="flex flex-wrap justify-end gap-2">
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            type="submit"
            kind="primary"
            busy={busy}
            disabled={blocked || listening || !sender || !to.trim() || !text.trim()}
          >
            {t("Save and review in Inbox")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
