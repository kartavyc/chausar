import { FileInput, ArrowLeft, ArrowRight } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Agent, ImportProvider } from "@/contracts";
import { useCall, useCurrentServer, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, Field, Input, Select } from "@/kit";
import { go } from "@/shell/router";
import { agentName } from "../agents/names";
import type { History } from "./history-reader";
import { historyLabel, sources } from "./history-label";
import { importReceipt, readExport, recordImport, rejectedImport } from "./history-import-queue";

export function ImportChat({ agents }: { agents: Agent[] }) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] }),
    online = useStatus().state === "online",
    enabled = useHas("conversations.import"),
    ws = useWorkspace(),
    server = useCurrentServer();
  const key = JSON.stringify([server.id, ws.id, ...agents.map((a) => a.id)]);
  if (me.error || me.data?.host_owner !== true || !enabled || !agents.length) return null;
  return <ImportEntry key={key} scope={key} agents={agents} online={online} />;
}

type Destination = { scope: string; agents: Agent[]; online: boolean };
function ImportEntry(props: Destination) {
  const [open, setOpen] = useState(false);
  return (
    <>
      {props.online && (
        <Button kind="ghost" icon={FileInput} onClick={() => setOpen(true)}>
          {t("Import a chat")}
        </Button>
      )}
      {open && <Review {...props} close={() => setOpen(false)} />}
    </>
  );
}

const pageSize = 20;
type FileResult = {
  name: string;
  status:
    | "{name} · Saved"
    | "{name} · Skipped"
    | "{name} · Cancelled"
    | "{name} · Save failed"
    | "{name} · Save unconfirmed";
  detail?: string;
};
function Review({ scope, agents, online, close }: Destination & { close: () => void }) {
  const call = useCall(),
    ws = useWorkspace();
  const picker = useRef<HTMLInputElement>(null);
  const active = useRef(false),
    saving = useRef(false),
    reading = useRef<AbortController | null>(null),
    stopAfterSave = useRef(false);
  const [busy, wait] = useState<"read" | "save" | "stopping" | null>(null);
  const [files, queue] = useState<File[]>([]);
  const [results, report] = useState<FileResult[]>([]);
  const [problem, fail] = useState("");
  const [format, setFormat] = useState<"auto" | "grok">("auto");
  const [all, list] = useState<History[]>([]);
  const [digest, setDigest] = useState("");
  const [index, select] = useState(0),
    [title, rename] = useState("");
  const [chosen, pick] = useState<Set<number>>(new Set()),
    [page, show] = useState(0);
  const [filter, search] = useState("");
  const [reviewing, review] = useState(false);
  const file = files[0];
  const total = files.length + results.length;
  const batch = total > 1;
  const chat = all[index];
  const receiptKey = chat ? JSON.stringify([scope, digest, index]) : "";
  const receipt = receiptKey && !busy ? importReceipt(receiptKey) : undefined;
  const blocked =
    receipt === "saved"
      ? t("This conversation was already imported here.")
      : receipt === "unconfirmed"
        ? t("Save was not confirmed. Check your chats for the result.")
        : "";
  const lengths = useMemo(() => {
    const encoder = new TextEncoder();
    return (chat?.turns ?? []).map((row) => encoder.encode(row.text).length);
  }, [chat]);
  const matches = useMemo(() => {
    if (reviewing) return [...chosen].sort((a, b) => a - b);
    const needle = filter.trim().toLowerCase();
    return (chat?.turns ?? []).flatMap((row, n) =>
      !needle || row.text.toLowerCase().includes(needle) ? [n] : [],
    );
  }, [chat, filter, reviewing, chosen]);
  const pages = Math.max(1, Math.ceil(matches.length / pageSize));
  const current = Math.min(page, pages - 1);
  const slice = matches.slice(current * pageSize, (current + 1) * pageSize);
  const hidden = chosen.size - slice.filter((i) => chosen.has(i)).length;
  const needsReview = !reviewing && hidden > 0;
  const bytes = Array.from(chosen).reduce((n, i) => n + (lengths[i] || 0), 0);
  const valid = chosen.size > 0 && chosen.size <= 200 && bytes <= 256 * 1024 && title.trim();
  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      reading.current?.abort();
    };
  }, []);
  const choose = (items: History[], i: number) => {
    const item = items[i];
    select(i);
    show(0);
    pick(new Set());
    search("");
    review(false);
    fail("");
    rename(item?.title.slice(0, 120) || (item ? t("{app} conversation", { app: sources[item.source] }) : ""));
  };
  const load = async (next?: File) => {
    reading.current?.abort();
    reading.current = null;
    list([]);
    setDigest("");
    choose([], 0);
    if (!next) {
      wait(null);
      return;
    }
    const read = new AbortController();
    reading.current = read;
    wait("read");
    try {
      const { chats, digest } = await readExport(next, format, read.signal);
      if (read.signal.aborted) return;
      setDigest(digest);
      list(chats);
      choose(chats, 0);
    } catch (err) {
      if (!read.signal.aborted)
        fail(err instanceof Error ? err.message : t("This chat file could not be read."));
    } finally {
      if (!read.signal.aborted) {
        reading.current = null;
        wait(null);
      }
    }
  };
  const finish = (result?: FileResult, cancel = false) => {
    const remaining = result ? files.slice(1) : files;
    report([
      ...results,
      ...(result ? [result] : []),
      ...(cancel ? remaining.map(({ name }) => ({ name, status: "{name} · Cancelled" as const })) : []),
    ]);
    const next = cancel ? [] : remaining;
    queue(next);
    void load(next[0]);
  };
  const cancel = () => {
    if (saving.current) {
      stopAfterSave.current = true;
      wait("stopping");
    } else finish(undefined, true);
  };
  const save = async () => {
    if (!file || !chat || !valid || !online || saving.current || blocked) return;
    if (needsReview) {
      show(0);
      review(true);
      return;
    }
    if (importReceipt(receiptKey)) {
      fail(t("Check your chats before trying again."));
      return;
    }
    recordImport(receiptKey, "unconfirmed");
    saving.current = true;
    wait("save");
    fail("");
    try {
      const saved = await call("conversations.import", {
        agent_ids: agents.map((a) => a.id),
        // Grok is in the engine schema. The generated types are refreshed with the engine build.
        source: chat.source as ImportProvider,
        title: title.trim(),
        turns: chat.turns.filter((_, n) => chosen.has(n)),
      });
      recordImport(receiptKey, "saved");
      if (!active.current) return;
      if (batch) finish({ name: file.name, status: "{name} · Saved" }, stopAfterSave.current);
      else {
        close();
        go("/chat/" + saved.id);
      }
    } catch (err) {
      const rejected = rejectedImport(err);
      if (rejected) recordImport(receiptKey);
      if (!active.current) return;
      const detail = rejected
        ? said(err.message)
        : t("Save was not confirmed. Check your chats for the result.");
      if (stopAfterSave.current)
        finish(
          {
            name: file.name,
            status: rejected ? "{name} · Save failed" : "{name} · Save unconfirmed",
            detail,
          },
          true,
        );
      else {
        fail(detail);
        wait(null);
      }
    } finally {
      saving.current = false;
    }
  };
  return (
    <Dialog
      open
      width="lg"
      title={t("Import a chat")}
      onOpenChange={(open) => {
        if (!open && !saving.current) close();
      }}
      actions={
        batch || chat ? (
          <>
            {chat && (
              <p role="status" className="mr-auto self-center text-xs text-fg2">
                {t("{n} of {all} selected · {kb} KB", {
                  n: chosen.size,
                  all: chat.turns.length,
                  kb: Math.ceil(bytes / 1024),
                })}
                {chat.skipped > 0 && " · " + t("Skipped {n} other entries", { n: chat.skipped })}
              </p>
            )}
            {batch ? (
              file ? (
                <>
                  <Button kind="ghost" disabled={busy === "stopping"} onClick={cancel}>
                    {t("Cancel import")}
                  </Button>
                  <Button
                    disabled={!!busy}
                    onClick={() =>
                      finish({ name: file.name, status: "{name} · Skipped", detail: blocked || problem })
                    }
                  >
                    {t("Skip file")}
                  </Button>
                </>
              ) : (
                <Button kind="primary" onClick={close}>
                  {t("Done")}
                </Button>
              )
            ) : (
              <Button
                disabled={!!busy}
                kind="ghost"
                onClick={() => {
                  queue([]);
                  void load();
                }}
              >
                {t("Choose another file")}
              </Button>
            )}
            {chat && (
              <Button disabled={!valid || !!blocked || !online} kind="primary" busy={!!busy} onClick={save}>
                {needsReview ? t("Review selection") : t("Save selected messages")}
              </Button>
            )}
          </>
        ) : undefined
      }
    >
      <div className="flex min-w-0 flex-col gap-3 text-sm">
        {batch && (
          <section aria-label={t("Import progress")} className="rounded-lg border p-3">
            <div role="status">
              <p>{t("{n} of {total} files processed", { n: results.length, total })}</p>
              {file && (
                <p className="font-medium wrap-anywhere">
                  {t("File {n} of {total} · {name}", { n: results.length + 1, total, name: file.name })}
                </p>
              )}
              {busy === "read" && <p>{t("Reading chat file…")}</p>}
              {busy === "stopping" && <p>{t("Stopping after the current save…")}</p>}
            </div>
            {results.length > 0 && (
              <ul className="mt-2 max-h-28 overflow-y-auto text-fg2">
                {results.map(({ name, status, detail }, i) => (
                  <li key={i} className="wrap-anywhere">
                    {t(status, { name })}
                    {detail && <p>{detail}</p>}
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
        {!chat && !batch && (
          <section className="flex flex-col items-start gap-3 rounded-xl border bg-inner p-5">
            <h3 className="text-base font-semibold">{t("Continue a previous conversation")}</h3>
            <Field label={t("Chat file format")}>
              <Select
                value={format}
                disabled={!!busy}
                onChange={(value) => {
                  setFormat(value === "grok" ? "grok" : "auto");
                  fail("");
                }}
                options={[
                  { value: "auto", label: t("Detect file format") },
                  { value: "grok", label: t("Grok session replay") },
                ]}
              />
            </Field>
            <p>
              {format === "grok"
                ? t(
                    "Choose Grok replays in JSON or JSONL with one session per file. Preview stays on this device.",
                  )
                : t(
                    "Choose ChatGPT conversations.json, Codex or Claude JSONL, or Grok replays in JSON or JSONL. Preview stays on this device.",
                  )}
            </p>
            <p>{t("You can choose multiple files to review and save one at a time.")}</p>
            <p className="text-fg2">
              {t(
                "Only text is included. Tool activity, attachments and hidden messages stay out. Check for personal details before saving.",
              )}
            </p>
            <input
              ref={picker}
              type="file"
              multiple
              disabled={!!busy}
              className="hidden"
              accept=".json,.jsonl,.ndjson"
              aria-label={t("Chat export")}
              onChange={(e) => {
                const selected = Array.from(e.currentTarget.files ?? []);
                e.currentTarget.value = "";
                if (!selected.length || reading.current) return;
                queue(selected);
                report([]);
                void load(selected[0]);
              }}
            />
            <Button icon={FileInput} kind="primary" busy={!!busy} onClick={() => picker.current?.click()}>
              {t("Choose chat files")}
            </Button>
          </section>
        )}
        {chat && (
          <>
            {all.length > 1 && (
              <Field label={t("Choose a conversation")}>
                <Select
                  disabled={!!busy}
                  value={String(index)}
                  onChange={(v) => choose(all, Number(v))}
                  options={all.map((c, i) => ({
                    value: String(i),
                    label: i + 1 + " · " + (c.title || sources[c.source]).slice(0, 100),
                  }))}
                />
              </Field>
            )}
            <Field label={t("Chat title")}>
              <Input
                value={title}
                maxLength={120}
                disabled={!!busy}
                onChange={(e) => rename(e.target.value)}
              />
            </Field>
            <div className="rounded-lg bg-inner p-3 text-fg2">
              <p className="font-medium wrap-anywhere text-fg">
                {t("Save to {name} · {agents}", {
                  name: ws.name,
                  agents: agents.map((a) => agentName(a)).join(", "),
                })}
              </p>
              <p>
                {t(
                  "Everyone with access to this workspace can read saved messages. No reply starts. Your next request can include this history.",
                )}
              </p>
            </div>
            {reviewing ? (
              <div className="flex items-center justify-between">
                <p>{t("Only selected messages")}</p>
                <Button
                  onClick={() => {
                    review(false);
                    show(0);
                  }}
                  disabled={!!busy}
                >
                  {t("Back to all messages")}
                </Button>
              </div>
            ) : (
              <>
                <Input
                  disabled={!!busy}
                  value={filter}
                  aria-label={t("Filter messages")}
                  placeholder={t("Filter messages")}
                  onChange={(e) => {
                    search(e.target.value);
                    show(0);
                  }}
                />
                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    disabled={!!busy || !matches.length || matches.length > 200}
                    onClick={() => pick(new Set([...chosen, ...matches]))}
                  >
                    {filter.trim() ? t("Select matching") : t("Select all messages")}
                  </Button>
                  {pages > 1 && (
                    <Button
                      disabled={!!busy || !slice.length}
                      onClick={() => pick(new Set([...chosen, ...slice]))}
                    >
                      {t("Select page")}
                    </Button>
                  )}
                  <Button disabled={!!busy || !chosen.size} kind="ghost" onClick={() => pick(new Set())}>
                    {t("Clear selection")}
                  </Button>
                </div>
              </>
            )}
            <div
              key={current + "-" + filter + "-" + index}
              className="max-h-72 divide-y overflow-y-auto rounded-lg border p-3"
            >
              {!slice.length && <p>{reviewing ? t("No messages selected") : t("No matching messages")}</p>}
              {slice.map((i) => {
                const row = chat.turns[i]!;
                return (
                  <section key={i} className="py-2">
                    <Checkbox
                      label={i + 1 + " · " + historyLabel(chat.source, row.speaker)}
                      checked={chosen.has(i)}
                      disabled={!!busy}
                      onChange={(on) =>
                        pick((old) => {
                          const next = new Set(old);
                          if (on) next.add(i);
                          else next.delete(i);
                          return next;
                        })
                      }
                    />
                    <p dir="auto" className="mt-1 pl-6 whitespace-pre-wrap wrap-anywhere text-fg2">
                      {row.text}
                    </p>
                  </section>
                );
              })}
            </div>
            {pages > 1 && (
              <div className="flex items-center justify-between">
                <Button icon={ArrowLeft} disabled={!!busy || !current} onClick={() => show(current - 1)}>
                  {t("Previous")}
                </Button>
                <span>
                  {current + 1} / {pages}
                </span>
                <Button
                  icon={ArrowRight}
                  disabled={!!busy || current + 1 >= pages}
                  onClick={() => show(current + 1)}
                >
                  {t("Next")}
                </Button>
              </div>
            )}
            {(chosen.size > 200 || bytes > 256 * 1024 || chat.turns.length > 200) && (
              <p>{t("Select up to 200 messages totalling at most 256 KB.")}</p>
            )}
          </>
        )}
        {(blocked || problem) && (
          <p role="alert" className="text-fail">
            {blocked || problem}
          </p>
        )}
        {!online && chat && !blocked && !busy && (
          <p role="status">{t("Try again once Chausar reconnects.")}</p>
        )}
      </div>
    </Dialog>
  );
}
