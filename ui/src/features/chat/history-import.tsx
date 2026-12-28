import { FileInput, ArrowLeft, ArrowRight } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Agent, ImportProvider } from "@/contracts";
import { useCall, useCurrentServer, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Select } from "@/kit";
import { go } from "@/shell/router";
import { agentName } from "../agents/names";
import { readHistory, type History } from "./history-reader";
import { historyLabel, sources } from "./history-label";

export function ImportChat({ agents }: { agents: Agent[] }) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] }),
    online = useStatus().state === "online",
    enabled = useHas("conversations.import"),
    ws = useWorkspace(),
    server = useCurrentServer();
  const [open, setOpen] = useState(false);
  const key = JSON.stringify([server.id, ws.id, ...agents.map((a) => a.id)]);
  if (!online || me.error || me.data?.host_owner !== true || !enabled || !agents.length) return null;
  return (
    <>
      <Button kind="ghost" icon={FileInput} onClick={() => setOpen(true)}>
        {t("Import a chat")}
      </Button>
      {open && <Review key={key} agents={agents} close={() => setOpen(false)} />}
    </>
  );
}

const pageSize = 20;
function Review({ agents, close }: { agents: Agent[]; close: () => void }) {
  const call = useCall(),
    ws = useWorkspace();
  const picker = useRef<HTMLInputElement>(null);
  const active = useRef(false),
    pending = useRef(false);
  const [busy, wait] = useState(false);
  const [problem, fail] = useState("");
  const [format, setFormat] = useState<"auto" | "grok">("auto");
  const [all, list] = useState<History[]>([]);
  const [index, select] = useState(0),
    [title, rename] = useState("");
  const [chosen, pick] = useState<Set<number>>(new Set()),
    [page, show] = useState(0);
  const [filter, search] = useState("");
  const [reviewing, review] = useState(false);
  const chat = all[index];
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
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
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
  const load = async (file: File) => {
    if (pending.current) return;
    fail("");
    if (file.size > 16 * 1024 * 1024) {
      fail(t("Choose an export under 16 MB."));
      return;
    }
    pending.current = true;
    wait(true);
    try {
      const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
      if (!active.current) return;
      const rows = readHistory(file.name, text, format);
      if (!rows.length) throw new Error();
      list(rows);
      choose(rows, 0);
    } catch {
      if (active.current)
        fail(
          format === "grok"
            ? t("No messages to import. Choose a file containing one Grok session replay.")
            : t(
                "No messages to import. Choose a ChatGPT conversations.json or a Codex or Claude JSONL file.",
              ),
        );
    } finally {
      pending.current = false;
      if (active.current) wait(false);
    }
  };
  const save = async () => {
    if (!chat || !valid || pending.current) return;
    if (needsReview) {
      show(0);
      review(true);
      return;
    }
    pending.current = true;
    wait(true);
    fail("");
    try {
      const saved = await call("conversations.import", {
        agent_ids: agents.map((a) => a.id),
        // Grok is in the engine schema. The generated types are refreshed with the engine build.
        source: chat.source as ImportProvider,
        title: title.trim(),
        turns: chat.turns.filter((_, n) => chosen.has(n)),
      });
      if (active.current) {
        close();
        go("/chat/" + saved.id);
      }
    } catch (err) {
      if (active.current)
        fail(err instanceof Error ? err.message : t("Check your chats before trying again."));
    } finally {
      pending.current = false;
      if (active.current) wait(false);
    }
  };
  return (
    <Dialog
      open
      width="lg"
      title={t("Import a chat")}
      onOpenChange={(open) => {
        if (!open && !pending.current) close();
      }}
      actions={
        chat ? (
          <>
            <p role="status" className="mr-auto self-center text-xs text-fg2">
              {t("{n} of {all} selected · {kb} KB", {
                n: chosen.size,
                all: chat.turns.length,
                kb: Math.ceil(bytes / 1024),
              })}
              {chat.skipped > 0 && " · " + t("Skipped {n} other entries", { n: chat.skipped })}
            </p>
            <Button
              disabled={busy}
              kind="ghost"
              onClick={() => {
                list([]);
                choose([], 0);
              }}
            >
              {t("Choose another file")}
            </Button>
            <Button disabled={!valid} kind="primary" busy={busy} onClick={save}>
              {needsReview ? t("Review selection") : t("Save selected messages")}
            </Button>
          </>
        ) : undefined
      }
    >
      <div className="flex min-w-0 flex-col gap-3 text-sm">
        {!chat ? (
          <section className="flex flex-col items-start gap-3 rounded-xl border bg-inner p-5">
            <h3 className="text-base font-semibold">{t("Continue a previous conversation")}</h3>
            <Field label={t("Chat file format")}>
              <Select
                value={format}
                disabled={busy}
                onChange={(value) => {
                  setFormat(value === "grok" ? "grok" : "auto");
                  fail("");
                }}
                options={[
                  { value: "auto", label: t("ChatGPT, Codex or Claude") },
                  { value: "grok", label: t("Grok session replay") },
                ]}
              />
            </Field>
            <p>
              {format === "grok"
                ? t("Choose one Grok session replay in JSON or JSONL. Preview stays on this device.")
                : t(
                    "Choose conversations.json from your ChatGPT export, or one Codex or Claude JSONL file. Preview stays on this device.",
                  )}
            </p>
            <p className="text-fg2">
              {t(
                "Only text is included. Tool activity, attachments and hidden messages stay out. Check for personal details before saving.",
              )}
            </p>
            <input
              ref={picker}
              type="file"
              className="hidden"
              accept=".json,.jsonl,.ndjson"
              aria-label={t("Chat export")}
              onChange={(e) => {
                const f = e.currentTarget.files?.[0];
                e.currentTarget.value = "";
                if (f) void load(f);
              }}
            />
            <Button icon={FileInput} kind="primary" busy={busy} onClick={() => picker.current?.click()}>
              {t("Choose chat file")}
            </Button>
          </section>
        ) : (
          <>
            {all.length > 1 && (
              <Field label={t("Choose a conversation")}>
                <Select
                  disabled={busy}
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
              <Input value={title} maxLength={120} disabled={busy} onChange={(e) => rename(e.target.value)} />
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
                  disabled={busy}
                >
                  {t("Back to all messages")}
                </Button>
              </div>
            ) : (
              <>
                <Input
                  disabled={busy}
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
                    disabled={busy || !matches.length || matches.length > 200}
                    onClick={() => pick(new Set([...chosen, ...matches]))}
                  >
                    {filter.trim() ? t("Select matching") : t("Select all messages")}
                  </Button>
                  {pages > 1 && (
                    <Button
                      disabled={busy || !slice.length}
                      onClick={() => pick(new Set([...chosen, ...slice]))}
                    >
                      {t("Select page")}
                    </Button>
                  )}
                  <Button disabled={busy || !chosen.size} kind="ghost" onClick={() => pick(new Set())}>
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
                      disabled={busy}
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
                <Button icon={ArrowLeft} disabled={busy || !current} onClick={() => show(current - 1)}>
                  {t("Previous")}
                </Button>
                <span>
                  {current + 1} / {pages}
                </span>
                <Button
                  icon={ArrowRight}
                  disabled={busy || current + 1 >= pages}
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
        {problem && (
          <p role="alert" className="text-fail">
            {problem}
          </p>
        )}
      </div>
    </Dialog>
  );
}
