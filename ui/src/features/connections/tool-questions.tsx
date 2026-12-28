// A pending question belongs to a live lookup. Closing this window discards any
// unfinished answers. Only the explicit send button passes values to the engine.
import { MessageSquareText } from "lucide-react";
import { useRef, useState } from "react";
import type { McpForm, McpFormField } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select } from "@/kit";
import { useOwner } from "@/shell/role";
import { ServerStartNotices } from "./server-start-notices";

export function ToolQuestions() {
  const supported = useHasAll(["mcp.forms", "mcp.answer_form"]);
  const owner = useOwner();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const allowed = owner === true && supported && online;
  const servers = useOp("mcp.list", {}, { enabled: allowed, topics: ["mcp_servers"] });
  const eligible = servers.data?.some(
    (s) =>
      s.enabled &&
      s.state === "ready" &&
      s.tools.some((tool) => tool.classified && (tool.effect === "read" || tool.effect === "fetch")),
  );
  return (
    <>
      <ServerStartNotices />
      {allowed && eligible && <Waiting key={ws.id} />}
    </>
  );
}

function Waiting() {
  const pending = useOp("mcp.forms", {}, { every: 2200, topics: ["mcp_servers"] });
  const [id, select] = useState<string>();
  if (!pending.data?.length || pending.error) return null;
  const forms = pending.data;
  const selected = forms.find((f) => f.id === id);
  return (
    <>
      <div className="fixed right-4 bottom-5 z-30 flex max-h-[40vh] max-w-[calc(100vw-2rem)] flex-col gap-2 overflow-y-auto">
        {!selected &&
          forms.map((f) => (
            <Button key={f.id} kind="primary" icon={MessageSquareText} onClick={() => select(f.id)}>
              <span className="truncate">{t("Review question from {name}", { name: f.server })}</span>
            </Button>
          ))}
      </div>
      {selected && (
        <Question
          key={selected.id}
          form={selected}
          close={() => {
            select(undefined);
            void pending.refetch();
          }}
        />
      )}
    </>
  );
}

function fieldName(f: McpFormField) {
  return f.title === f.name ? f.name : f.title + " (" + f.name + ")";
}

type Values = Record<string, number | string | boolean>;
function collect(fields: McpFormField[], answers: Record<string, string>): Values | undefined {
  const values: Values = Object.create(null);
  for (const f of fields) {
    const raw = Object.hasOwn(answers, f.name) ? answers[f.name]?.trim() : "";
    if (!raw) {
      if (f.required) return;
      continue;
    }
    if (f.kind === "boolean") {
      if (raw !== "yes" && raw !== "no") return;
      values[f.name] = raw === "yes";
    } else if (f.kind === "choice") {
      if (!f.choices.includes(raw)) return;
      values[f.name] = raw;
    } else {
      const n = f.kind === "text" ? Array.from(raw).length : Number(raw);
      if (
        !Number.isFinite(n) ||
        Math.abs(n) > Number.MAX_SAFE_INTEGER ||
        (f.kind === "integer" && !Number.isInteger(n)) ||
        (f.min != null && n < f.min) ||
        (f.max != null && n > f.max)
      )
        return;
      values[f.name] = f.kind === "text" ? raw : n;
    }
  }
  if (Object.keys(values).length) return values;
}

function Question({ form, close }: { form: McpForm; close: () => void }) {
  const call = useCall();
  const sent = useRef(false);
  const [answers, set] = useState<Record<string, string>>({});
  const [review, setReview] = useState<Values>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<EngineError>();
  const values = collect(form.fields, answers);
  const respond = async (accept: boolean) => {
    if (sent.current || (accept && !review)) return;
    sent.current = true;
    setPending(true);
    setError(undefined);
    try {
      await call("mcp.answer_form", { id: form.id, accept, values: accept ? review : null });
      close();
    } catch (e) {
      const cause = asError(e);
      setError(cause);
      if (cause.code !== "uncertain") {
        sent.current = false;
        setReview(undefined);
      }
    } finally {
      setPending(false);
    }
  };
  const blocked = pending || error?.code === "uncertain";
  const time = new Date(form.expires_at).toLocaleTimeString(locale(), {
    hour: "numeric",
    minute: "2-digit",
    second: "2-digit",
  });
  return (
    <Dialog
      open
      onOpenChange={(v) => !v && !pending && close()}
      title={t("Tool question")}
      about={t("Answer by {time} or the question expires.", { time })}
      actions={
        <>
          <Button kind="ghost" disabled={blocked} onClick={() => void respond(false)}>
            {t("Decline question")}
          </Button>
          {review ? (
            <>
              <Button disabled={blocked} onClick={() => setReview(undefined)}>
                {t("Edit")}
              </Button>
              <Button kind="primary" disabled={blocked} busy={pending} onClick={() => void respond(true)}>
                {t("Send these answers")}
              </Button>
            </>
          ) : (
            <Button kind="primary" disabled={!values || blocked} onClick={() => setReview(values)}>
              {t("Review answers")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <div className="rounded-md border border-line p-3">
          <p className="font-medium">
            <bdi>{form.server}</bdi> · <bdi>{form.tool}</bdi>
          </p>
          <p className="text-sm text-fg2">
            <bdi>{form.destination}</bdi>
          </p>
        </div>
        <p className="text-fg2">
          {t(
            "This tool receives your answers and may repeat them in chat. Never enter passwords, codes, payment details or other private information.",
          )}
        </p>
        <p className="border-l-2 border-line-strong pl-3">
          <span className="block text-xs text-mute">{t("From the tool")}</span>
          <bdi>{form.message}</bdi>
        </p>
        {error && <ErrorNote error={error} />}
        {review ? (
          <dl className="space-y-3">
            {form.fields.map((f) => {
              const key = f.name;
              const v = review[key];
              if (v === undefined) return null;
              return (
                <div key={key}>
                  <dt className="text-sm text-fg2">
                    <bdi>{fieldName(f)}</bdi>
                  </dt>
                  <dd className="font-medium">
                    <bdi>{typeof v === "boolean" ? (v ? t("Yes") : t("No")) : String(v)}</bdi>
                  </dd>
                </div>
              );
            })}
          </dl>
        ) : (
          form.fields.map((f) => {
            const update = (next: string) => set((old) => ({ ...old, [f.name]: next }));
            const value = Object.hasOwn(answers, f.name) ? (answers[f.name] ?? "") : "";
            const label = fieldName(f);
            const limit =
              f.min != null || f.max != null
                ? [f.min != null ? "≥ " + f.min : "", f.max != null ? "≤ " + f.max : ""]
                    .filter(Boolean)
                    .join(" · ")
                : "";
            return (
              <Field
                key={f.name}
                label={label}
                optional={!f.required}
                hint={[f.help, limit].filter(Boolean).join(" · ")}
              >
                {f.kind === "choice" || f.kind === "boolean" ? (
                  <div className="flex gap-2">
                    <Select<string>
                      value={value || null}
                      onChange={update}
                      disabled={blocked}
                      options={
                        f.kind === "choice"
                          ? f.choices.map((k) => ({ label: k, value: k }))
                          : [
                              { value: "yes", label: t("Yes") },
                              { value: "no", label: t("No") },
                            ]
                      }
                    />
                    {!f.required && value && (
                      <Button disabled={blocked} size="sm" onClick={() => update("")}>
                        {t("Clear")}
                      </Button>
                    )}
                  </div>
                ) : (
                  <Input
                    type={f.kind === "text" ? "text" : "number"}
                    step={f.kind === "integer" ? 1 : "any"}
                    disabled={blocked}
                    value={value}
                    onChange={(e) => update(e.target.value)}
                    autoComplete="off"
                    spellCheck={false}
                  />
                )}
              </Field>
            );
          })
        )}
      </div>
    </Dialog>
  );
}
