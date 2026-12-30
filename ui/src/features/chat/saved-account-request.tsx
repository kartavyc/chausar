import { useId, useLayoutEffect, useRef, useState } from "react";
import {
  type Input,
  type Output,
  type QuestionPart,
  asError,
  useCall,
  useCurrentServer,
  useEvents,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { cleanText } from "@/features/agents/names";
import { locale, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Waiting } from "@/kit";

type Request = Input<"messages.saved_account_request">;
type Review = Output<"messages.saved_account_request">;

export function SavedAccountRequest({
  part,
  chat,
  message,
}: {
  part: QuestionPart;
  chat: string;
  message: string;
}) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll(["messages.saved_account_request", "messages.answer_saved_account"]);
  const host = supported && online && !me.error && me.data?.host_owner && workspace.state === "active";
  const title = t("Choose a saved {service} account", { service: part.text });
  const done = part.answer || part.gone;
  return (
    <section
      aria-label={title}
      className="my-3 grid gap-2 rounded-lg border border-line-strong bg-surface p-4"
    >
      <p className="font-semibold wrap-anywhere">{title}</p>
      {done ? (
        <p role="status" className="text-sm text-fg2">
          {said(done)}
        </p>
      ) : host ? (
        <Picker
          key={JSON.stringify([server.id, server.url, workspace.id, chat, message, part.id])}
          request={{ id: part.id, conversation_id: chat, message_id: message }}
          title={title}
        />
      ) : (
        <p className="text-sm text-fg2">{t("Only the owner can choose an account on the host computer.")}</p>
      )}
    </section>
  );
}

// A reference distinguishes two connections to the engine, but the owner
// can only compare the visible name and time. Never make them guess.
function reviewOptions(info?: Review) {
  if (!info?.accounts.length) return [];
  const format = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "medium" });
  const counts = new Map<string, number>();
  const options = info.accounts.map((account) => {
    const label = cleanText(account.label);
    const added = t("Added {date}", { date: format.format(account.added_at) });
    const key = JSON.stringify([label.normalize("NFKC").trim().replace(/\s+/g, " ").toLowerCase(), added]);
    counts.set(key, (counts.get(key) ?? 0) + 1);
    return { label, added, key, choice: account.choice };
  });
  return options.map((a) => ({ ...a, ambiguous: counts.get(a.key)! > 1 }));
}

// Fetch labels only while the host owner is reviewing this one question.
// Keep them out of chat, drafts and the shared query cache.
function Picker({ request, title }: { request: Request; title: string }) {
  const call = useCall();
  const workspace = useWorkspace();
  const group = useId();
  const [open, show] = useState(false);
  const [info, setInfo] = useState<Review>();
  const [selected, select] = useState<string>();
  const [error, setError] = useState<string>();
  const [done, settle] = useState<string>();
  const [busy, setBusy] = useState(false);
  const operation = useRef<AbortController>(null);
  const timer = useRef<number>(undefined);
  useLayoutEffect(
    () => () => {
      operation.current?.abort();
      window.clearTimeout(timer.current);
    },
    [call],
  );

  function close() {
    operation.current?.abort();
    operation.current = null;
    window.clearTimeout(timer.current);
    select(undefined);
    setInfo(undefined);
    show(false);
  }
  useEvents((event) => {
    if (!open || busy || (event.workspace_id && event.workspace_id !== workspace.id)) return;
    if (
      ["devices", "workspaces", "holds", "policies", "connections", "mcp_servers", "agents"].includes(
        event.topic,
      )
    ) {
      close();
      setError(t("The account or access changed. Check again before choosing."));
    }
  });
  async function review() {
    if (operation.current) return;
    const attempt = new AbortController();
    operation.current = attempt;
    setError(undefined);
    show(true);
    const start = Date.now();
    try {
      const next = await call("messages.saved_account_request", request, attempt.signal);
      attempt.signal.throwIfAborted();
      setInfo(next);
      timer.current = window.setTimeout(
        () => {
          if (operation.current) return;
          close();
          settle("This saved account request expired.");
        },
        Math.max(0, next.remaining_ms - (Date.now() - start)),
      );
    } catch (e) {
      if (attempt.signal.aborted) return;
      show(false);
      setError(said(asError(e).message));
    } finally {
      if (operation.current === attempt) operation.current = null;
    }
  }
  const options = reviewOptions(info);
  const chosen = options.find((a) => !a.ambiguous && a.choice === selected);
  async function answer(choice?: string) {
    if (operation.current || !info || (choice && choice !== chosen?.choice)) return;
    const attempt = new AbortController();
    operation.current = attempt;
    setBusy(true);
    try {
      await call("messages.answer_saved_account", { request, choice }, attempt.signal);
      settle(choice ? "Saved account selected." : "Saved account request declined.");
    } catch (e) {
      if (!attempt.signal.aborted) setError(said(asError(e).message));
    } finally {
      if (operation.current === attempt) {
        setBusy(false);
        close();
      }
    }
  }
  if (done)
    return (
      <p role="status" className="text-sm text-fg2">
        {said(done)}
      </p>
    );
  return (
    <>
      <p className="text-sm text-fg2">
        {t("Your sign-in stays private. Choosing an account gives no new permissions.")}
      </p>
      {error && (
        <p role="alert" className="text-sm text-fail">
          {error}
        </p>
      )}
      <div>
        <Button size="sm" onClick={() => void review()} disabled={open}>
          {t("Review saved accounts")}
        </Button>
      </div>
      <Dialog
        open={open}
        title={title}
        onOpenChange={(next) => {
          if (!next && !busy) close();
        }}
        actions={
          <>
            <Button disabled={busy} onClick={close}>
              {t("Cancel")}
            </Button>
            {info && (
              <Button disabled={busy} onClick={() => void answer()}>
                {t("Decline request")}
              </Button>
            )}
            {!!info?.accounts.length && (
              <Button kind="primary" disabled={!chosen || busy} onClick={() => void answer(selected)}>
                {t("Choose this account")}
              </Button>
            )}
          </>
        }
      >
        {!info ? (
          <Waiting />
        ) : (
          <div className="grid gap-3">
            <p className="wrap-anywhere">
              {t("For {agent} in {workspace}", {
                agent: cleanText(info.agent),
                workspace: cleanText(workspace.name),
              })}
            </p>
            {!info.accounts.length ? (
              <p>
                {t("No saved account is available for this request. You can decline and continue the chat.")}
              </p>
            ) : (
              <>
                <p className="text-sm text-fg2">
                  {t(
                    "The agent gets only the account ID for this request. Passwords and keys stay private. Nothing is sent from the account.",
                  )}
                </p>
                {options.some((a) => a.ambiguous) && (
                  <p role="status">
                    {t(
                      "Accounts with the same name and time are unavailable. Choose another account or decline this request.",
                    )}
                  </p>
                )}
                <fieldset disabled={busy}>
                  <legend className="sr-only">{title}</legend>
                  {options.map((account) => (
                    <label
                      key={account.choice}
                      aria-label={account.label + ", " + account.added}
                      className="flex min-h-11 cursor-pointer items-center gap-3 border-b border-line py-2 has-disabled:cursor-default"
                    >
                      <input
                        type="radio"
                        name={group}
                        disabled={account.ambiguous}
                        checked={chosen?.choice === account.choice}
                        onChange={() => select(account.choice)}
                      />
                      <span className="min-w-0">
                        <bdi className="block wrap-anywhere">{account.label}</bdi>
                        <span className="text-sm text-mute">{account.added}</span>
                      </span>
                    </label>
                  ))}
                </fieldset>
              </>
            )}
            <p className="text-sm text-mute">
              {t("Choose by {time}.", {
                time: new Intl.DateTimeFormat(locale(), { timeStyle: "short" }).format(info.expires_at),
              })}
            </p>
          </div>
        )}
      </Dialog>
    </>
  );
}
