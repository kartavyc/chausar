// A pending question belongs to a live call. Closing this window discards any
// unfinished answers. Only the explicit send button passes values to the engine.
import { MessageSquareText } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Effect, McpForm, McpServer } from "@/contracts";
import {
  asError,
  type EngineError,
  useCall,
  useHasAll,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { ServerStartNotices } from "./server-start-notices";
import { effectWords } from "./words";
import { QuestionInput } from "./tool-question-fields";
import {
  type Answers,
  type QuestionField,
  choiceTitle,
  collectAnswers,
  fieldTitle,
  initialDraft,
} from "./tool-question-values";

// Older engines return a single question without a round number.
type QuestionForm = McpForm & {
  round?: number;
  write?: { effect: Effect; arguments: Record<string, string> } | null;
};

export function ToolQuestions() {
  const supported = useHasAll(["mcp.forms", "mcp.answer_form"]);
  const owner = useOwner();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const allowed = owner === true && supported && online;
  const servers = useOp("mcp.list", {}, { enabled: allowed, topics: ["mcp_servers"] });
  const eligible = servers.data?.filter(
    (s) =>
      s.workspace_id === ws.id &&
      s.enabled &&
      !s.restricted &&
      !s.asking &&
      (!s.offered || s.offered.current) &&
      s.state === "ready" &&
      s.tools.some(
        (tool) => tool.classified && ["read", "fetch", "write", "send", "publish"].includes(tool.effect),
      ),
  );
  return (
    <>
      <ServerStartNotices />
      {allowed && !servers.error && !!eligible?.length && <Waiting key={ws.id} servers={eligible} />}
    </>
  );
}

function matches(form: QuestionForm, server: McpServer) {
  const transport = server.transport;
  const destination = transport.kind === "stdio" ? transport.command : transport.url;
  return (
    server.id === form.server_id &&
    server.title === form.server &&
    destination === form.destination &&
    server.tools.some(
      (tool) =>
        tool.name === form.tool &&
        tool.classified &&
        (form.write
          ? ["write", "send", "publish"].includes(tool.effect) && tool.effect === form.write.effect
          : tool.effect === "read" || tool.effect === "fetch"),
    )
  );
}

function Waiting({ servers }: { servers: McpServer[] }) {
  const pending = useOp("mcp.forms", {}, { every: 2200, topics: ["mcp_servers"] });
  const [id, select] = useState<string>();
  const [closed, setClosed] = useState(new Map<string, number>());
  const [now, setNow] = useState(Date.now);
  const forms = (pending.data ?? []).filter(
    (form) =>
      !closed.has(form.id) && form.expires_at > now && servers.some((server) => matches(form, server)),
  );
  const deadline = Math.min(...forms.map((f) => f.expires_at));
  const selected = forms.find((f) => f.id === id);
  const reviewing = selected?.expires_at === deadline;
  useEffect(() => {
    if (!Number.isFinite(deadline)) return;
    const timer = setTimeout(
      () => {
        if (reviewing) toast({ title: t("Tool question"), about: t("Expired") });
        setNow(Math.max(deadline, Date.now()));
      },
      Math.max(0, deadline - Date.now()),
    );
    return () => clearTimeout(timer);
  }, [deadline, reviewing]);
  if (pending.error || !forms.length) return null;
  return (
    <>
      <div className="fixed right-4 bottom-5 z-30 flex max-h-[40vh] max-w-[calc(100vw-2rem)] flex-col gap-2 overflow-y-auto">
        {!selected &&
          forms.map((f) => (
            <Button key={f.id} kind="primary" icon={MessageSquareText} onClick={() => select(f.id)}>
              <span className="truncate">
                {f.round && f.round > 1
                  ? t("Review question {number} from {name}", { number: f.round, name: f.server })
                  : t("Review question from {name}", { name: f.server })}
              </span>
            </Button>
          ))}
      </div>
      {selected && (
        <Question
          key={selected.id}
          form={selected}
          close={() => {
            // A stale poll must not offer a dismissed form a second time.
            setClosed((old) =>
              new Map([...old].filter(([, until]) => until > Date.now())).set(
                selected.id,
                selected.expires_at,
              ),
            );
            // Polling can deliver a follow-up before the previous submission resolves.
            select((current) => (current === selected.id ? undefined : current));
            void pending.refetch();
          }}
        />
      )}
    </>
  );
}

function Question({ form, close }: { form: QuestionForm; close: () => void }) {
  const fields: QuestionField[] = form.fields;
  const workspace = useWorkspace();
  const call = useCall();
  const schema = useOperations().data?.get("mcp.answer_form")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const sent = useRef(false);
  const [draft, setDraft] = useState(() => initialDraft(fields));
  const [review, setReview] = useState<Answers>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<EngineError>();
  const values = collectAnswers(fields, draft);
  const respond = async (action: "accept" | "decline" | "cancel") => {
    const accept = action === "accept";
    if (sent.current || (accept && !review) || Date.now() >= form.expires_at) return;
    sent.current = true;
    setPending(true);
    setError(undefined);
    try {
      await call("mcp.answer_form", {
        id: form.id,
        ...(!!schema?.properties?.server_id && { server_id: form.server_id }),
        // Older engines can only end a question with a decline.
        ...(action === "cancel" && !!schema?.properties?.cancel && { cancel: true }),
        accept,
        values: accept ? review : null,
        ...(accept && form.write && { reviewed_write: form.write.effect }),
      });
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
  const dismiss = () => {
    if (pending) return;
    if (error?.code === "uncertain") close();
    else void respond("cancel");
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
      onOpenChange={(open) => !open && dismiss()}
      title={t("Tool question")}
      about={t("Answer by {time} or the question expires.", { time })}
      actions={
        <>
          <Button kind="ghost" disabled={pending} onClick={dismiss}>
            {error?.code === "uncertain" ? t("Close") : t("Cancel")}
          </Button>
          <Button kind="ghost" disabled={blocked} onClick={() => void respond("decline")}>
            {t("Decline question")}
          </Button>
          {review ? (
            <>
              <Button disabled={blocked} onClick={() => setReview(undefined)}>
                {t("Edit")}
              </Button>
              <Button kind="primary" disabled={blocked} busy={pending} onClick={() => void respond("accept")}>
                {form.write ? t("Send answers and continue") : t("Send these answers")}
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
          <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
            <dt className="text-fg2">{t("Workspace")}</dt>
            <dd>
              <bdi>{workspace.name}</bdi>
            </dd>
            <dt className="text-fg2">{t("Connection")}</dt>
            <dd className="font-medium">
              <bdi>{form.server}</bdi>
            </dd>
            <dt className="text-fg2">{t("Address")}</dt>
            <dd>
              <bdi>{form.destination}</bdi>
            </dd>
            <dt className="text-fg2">{t("Tool")}</dt>
            <dd>
              <bdi>{form.tool}</bdi>
            </dd>
          </dl>
        </div>
        {form.round && form.round > 1 && (
          <p className="font-medium">
            {t("Question {number} for the same request. Review these answers separately.", {
              number: form.round,
            })}
          </p>
        )}
        {form.write && (
          <section className="space-y-2 rounded-md border border-line-strong p-3">
            <h3 className="font-medium">{t("Original request")}</h3>
            <p>{effectWords(form.write.effect)}</p>
            <dl className="space-y-1">
              {Object.entries(form.write.arguments).map(([key, value]) => (
                <div key={key}>
                  <dt className="text-sm text-fg2">
                    <bdi>{key}</bdi>
                  </dt>
                  <dd className="whitespace-pre-wrap">
                    <bdi>{value}</bdi>
                  </dd>
                </div>
              ))}
            </dl>
            <p className="font-medium">
              {t(
                "The tool has already received this request. Your answers may change what it does. Declining cannot undo changes it has made.",
              )}
            </p>
          </section>
        )}
        <p className="text-fg2">
          {t(
            "This tool receives your answers and may repeat them in chat. Never enter passwords, codes, payment details or other private information.",
          )}
        </p>
        <p className="border-l-2 border-line-strong pl-3">
          <span className="block text-xs text-mute">{t("From the tool")}</span>
          <bdi>{form.message}</bdi>
        </p>
        {!review && fields.some((field) => field.default_value !== undefined) && (
          <p className="text-sm text-fg2">{t("The tool filled in some suggested answers.")}</p>
        )}
        {error && <ErrorNote error={error} />}
        {review ? (
          <ReviewedAnswers fields={fields} values={review} />
        ) : (
          fields.map((field) => (
            <QuestionInput
              key={field.name}
              field={field}
              value={draft.get(field.name)}
              disabled={blocked}
              onChange={(raw) =>
                setDraft((old) => {
                  const next = new Map(old);
                  if (raw === undefined) next.delete(field.name);
                  else next.set(field.name, raw);
                  return next;
                })
              }
            />
          ))
        )}
      </div>
    </Dialog>
  );
}

function ReviewedAnswers({ fields, values }: { fields: QuestionField[]; values: Answers }) {
  if (!Object.keys(values).length) return <p>{t("No answers to send.")}</p>;
  return (
    <dl className="space-y-3">
      {fields.map((field) => {
        const value = values[field.name];
        if (value === undefined) return null;
        return (
          <div key={field.name}>
            <dt className="text-sm text-fg2">
              <bdi>{fieldTitle(field)}</bdi>
            </dt>
            <dd className="font-medium whitespace-pre-wrap">
              {Array.isArray(value) ? (
                value.length ? (
                  <ul className="list-disc pl-5">
                    {value.map((choice) => (
                      <li key={choice}>
                        <bdi>{choiceTitle(field, choice)}</bdi>
                      </li>
                    ))}
                  </ul>
                ) : (
                  t("No options selected")
                )
              ) : (
                <bdi>
                  {typeof value === "boolean"
                    ? value
                      ? t("Yes")
                      : t("No")
                    : field.kind === "choice"
                      ? choiceTitle(field, String(value))
                      : String(value)}
                </bdi>
              )}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}
