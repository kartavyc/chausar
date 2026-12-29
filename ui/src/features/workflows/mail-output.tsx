import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";
import type { NewStep } from "./model";
import type { Names } from "./names";
import type { SetupProps } from "./setup";
import { ToolIssues } from "./typed-tool-input";
import { ValueField } from "./values";

const email = new Set(["gmail", "mail", "outlook"]);
const triggerMessage = "{{ trigger.message_id }}";
export const incomingReply = () => ({
  reply_to_message_id: triggerMessage,
  thread_id: "{{ trigger.thread_id }}",
  route: "{{ trigger.event.reply_route }}",
  to: "{{ trigger.from }}",
});
const presets = [
  { id: "reply", title: "Reply to the incoming email", tool: "inbox.send", reply: true },
  { id: "reply-draft", title: "Draft a reply to the incoming email", tool: "inbox.draft", reply: true },
  { id: "send", title: "Send a new email", tool: "inbox.send", reply: false },
  { id: "draft", title: "Draft a new email", tool: "inbox.draft", reply: false },
] as const;

export function mailSteps(names: Pick<Names, "tools">, query: string) {
  return presets.flatMap(({ id, title, tool, reply }) => {
    const label = t(title);
    if (!names.tools.has(tool) || !label.toLowerCase().includes(query)) return [];
    const input = reply ? incomingReply() : { channel: "", from: { connection_id: "", account_id: "" } };
    const step: NewStep = { kind: "tool", title: label, config: { tool, input } };
    return [
      { id, step, about: t(tool === "inbox.draft" ? "Save in Inbox" : "Uses your sending permissions") },
    ];
  });
}

type From = { connection_id?: string; account_id?: string };

export function mailOutput(tool: string, input: Record<string, unknown>) {
  if (tool !== "inbox.draft" && tool !== "inbox.send") return undefined;
  if (input.reply_to_message_id === triggerMessage) return "reply";
  if (!input.thread_id && !input.draft_id && (input.from as From | undefined)?.account_id !== undefined)
    return "new";
}

export function MailOutputSetup({
  mode,
  input,
  issues,
  ...props
}: SetupProps & {
  mode: "reply" | "new";
  input: Record<string, unknown>;
  issues: Map<string, WorkflowProblem[]>;
}) {
  const { set } = props;
  const q = useOp("connections.list", {}, { enabled: mode === "new", topics: ["connections"] });
  const accounts = (q.data ?? []).filter(
    (a) =>
      email.has(a.connector) &&
      a.account?.id &&
      !a.orphaned &&
      (a.state === "ready" || a.state === "needs_attention"),
  );
  const from = input.from as From | undefined;
  const selected = accounts.find((a) => a.id === from?.connection_id && a.account?.id === from?.account_id);
  const options = accounts.map((a) => ({
    value: a.id,
    label: [a.account?.email || a.label, a.connector].join(" · "),
  }));
  const missing = from?.connection_id && !selected;
  if (missing) options.push({ value: "missing", label: t("Account unavailable") });
  const setValue = (field: string, v: unknown) => {
    set({ input: { ...input, [field]: v === "" ? undefined : v } }, `input.${field}`);
  };
  const notes = (path: string, severity: WorkflowProblem["severity"]) => {
    const list = issues.get(path)?.filter((p) => p.severity === severity) ?? [];
    return list.length ? <ToolIssues issues={list} at={path} /> : undefined;
  };
  const error = (field: string) => notes(`input.${field}`, "error");
  return (
    <>
      {mode === "reply" ? (
        <>
          <p className="text-sm text-mute">
            {t("Replies to the email that started this run, from the account that received it.")}
          </p>
          {["thread_id", "reply_to_message_id", "route"].map((field) => {
            const path = `input.${field}`;
            return (
              issues.has(path) && (
                <div key={field} data-workflow-input={path} tabIndex={-1}>
                  {error(field)}
                  {notes(path, "warning")}
                </div>
              )
            );
          })}
        </>
      ) : (
        <>
          <div data-workflow-input="input.from" tabIndex={-1}>
            <Field label={t("Sending account")} error={error("from")}>
              <Select
                label={t("Sending account")}
                value={selected?.id ?? (missing ? "missing" : undefined)}
                placeholder={t("Choose an email account")}
                options={options}
                onChange={(id) => {
                  const a = accounts.find((row) => row.id === id);
                  if (!a?.account?.id) return;
                  set({
                    input: {
                      ...input,
                      channel: a.connector,
                      from: { connection_id: a.id, account_id: a.account.id },
                    },
                  });
                }}
              />
            </Field>
            {missing && !q.isPending && (
              <p role="alert" className="text-sm text-fail">
                {t("Reconnect the selected email account or choose another one.")}
              </p>
            )}
            {notes("input.from", "warning")}
          </div>
          <div data-workflow-input="input.to" tabIndex={-1}>
            <ValueField
              label={t("To")}
              value={input.to}
              error={error("to")}
              onChange={(v) => setValue("to", v)}
            />
            {notes("input.to", "warning")}
          </div>
        </>
      )}
      <div data-workflow-input="input.subject" tabIndex={-1}>
        <ValueField
          label={t("Subject")}
          optional={mode === "reply"}
          value={input.subject}
          error={error("subject")}
          onChange={(v) => setValue("subject", v)}
        />
        {notes("input.subject", "warning")}
      </div>
      <div data-workflow-input="input.text" tabIndex={-1}>
        <ValueField
          label={t("Message")}
          long
          value={input.text}
          error={error("text")}
          onChange={(v) => setValue("text", v)}
        />
        {notes("input.text", "warning")}
      </div>
    </>
  );
}
import type { WorkflowProblem } from "@/contracts";
