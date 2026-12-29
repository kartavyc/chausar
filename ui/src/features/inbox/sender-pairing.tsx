import { useEffect, useRef, useState } from "react";
import type { SenderPairingCode, Thread } from "@/contracts";
import { asError, type EngineError, useCall, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, CopyButton, Dialog, ErrorNote, Field, Select, useNow } from "@/kit";
import { useOwner } from "@/shell/role";

/** Services that vouch for who wrote. The engine decides; this only saves asking about the rest. */
const CHANNELS = ["telegram", "whatsapp"];
const TOPICS = ["inbox", "connections", "agents"];

/** Where a code stands. `live` is when the engine says this chat's current code ends. */
export function pairingStep(
  made: SenderPairingCode | undefined,
  assigned: string | null | undefined,
  live: number | null | undefined,
  now: number,
  identified = false,
): "choose" | "confirm" | "waiting" | "moved" | "ended" {
  if (!made) return "choose";
  if (assigned === made.agent_id) return "moved";
  if (live !== made.expires_at || live <= now) return "ended";
  return identified ? "confirm" : "waiting";
}

/** The owner lets a sender hand their own direct chat to an agent, with a one-time code. */
export function SenderPairing({
  thread,
  revision,
  name,
}: {
  thread: Thread;
  revision: string;
  name?: string;
}) {
  const owner = useOwner();
  const { byId } = useAgents();
  const now = useNow();
  const [open, setOpen] = useState(false);
  const offered = owner === true && !thread.group_chat && CHANNELS.includes(thread.channel);
  const pairing = useOp(
    "inbox.pairing",
    { thread_id: thread.id },
    // A refused code is not announced, so the open window asks.
    { enabled: offered, topics: TOPICS, every: open ? 5000 : undefined },
  );
  const status = pairing.isError ? undefined : pairing.data;
  if (!offered || (!open && !status?.available)) return null;
  const pending = !open && (status?.expires_at ?? 0) > now ? status?.agent_id : undefined;
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
      {pending && (
        <>
          {status?.awaiting_confirmation ? (
            <Confirmation agent={agentName(byId.get(pending))} until={status.expires_at!} now={now} />
          ) : (
            <p role="status" className="text-mute">
              {t("A pairing code for {agent} is waiting to be used.", {
                agent: agentName(byId.get(pending)),
              })}
            </p>
          )}
          <Cancel
            thread={thread.id}
            identified={status?.awaiting_confirmation}
            done={() => void pairing.refetch()}
          />
        </>
      )}
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Pair with an agent")}
      </Button>
      {open && (
        <Pair
          thread={thread}
          revision={revision}
          name={name || t("this person")}
          // The last answer still stands if one check fails.
          live={pairing.data?.expires_at}
          identified={pairing.data?.awaiting_confirmation}
          refresh={() => pairing.refetch()}
          onClose={() => setOpen(false)}
        />
      )}
    </div>
  );
}

function replyInstructions(agent: string) {
  return t(
    "To switch to {agent}, they must use Reply on their code message and type exactly “Confirm pairing”.",
    { agent },
  );
}

function Confirmation({ agent, until, now }: { agent: string; until: number; now: number }) {
  return (
    <div role="status">
      <p>{t("Code received. The chat has not moved yet.")}</p>
      <p>{replyInstructions(agent)}</p>
      <p className="text-sm text-mute">
        {t("Confirm within {n} min.", { n: Math.ceil((until - now) / 60_000) })}
      </p>
    </div>
  );
}

function Cancel({
  thread,
  identified,
  done,
}: {
  thread: string;
  identified?: boolean | null;
  done: () => void;
}) {
  const call = useCall();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  return (
    <>
      <Button
        size="sm"
        busy={busy}
        onClick={() => {
          setBusy(true);
          setError(undefined);
          call("inbox.pair_cancel", { thread_id: thread })
            .then(done, (e: unknown) => setError(asError(e)))
            .finally(() => setBusy(false));
        }}
      >
        {identified ? t("Cancel pairing") : t("Cancel this code")}
      </Button>
      {error && <ErrorNote error={error} />}
    </>
  );
}

function Pair({
  thread,
  revision,
  name,
  live,
  identified,
  refresh,
  onClose,
}: {
  thread: Thread;
  revision: string;
  name: string;
  /** When the engine's live code for this chat ends. */
  live?: number | null;
  identified?: boolean | null;
  refresh: () => Promise<unknown>;
  onClose: () => void;
}) {
  const { team, byId } = useAgents();
  const call = useCall();
  const now = useNow(true);
  const [agent, setAgent] = useState<string | null>(null);
  // Kept here only, never in the query cache: it goes when the window closes.
  const [made, setMade] = useState<SenderPairingCode>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const shown = useRef(true);
  useEffect(() => {
    shown.current = true;
    return () => void (shown.current = false);
  }, []);
  const make = async () => {
    if (!agent) return;
    setBusy(true);
    setError(undefined);
    setMade(undefined);
    try {
      const code = await call("inbox.pair_start", {
        thread_id: thread.id,
        reply_revision: revision,
        agent_id: agent,
      });
      // Without this the last answer, from before the code, would say it is over.
      await refresh();
      if (shown.current) setMade(code);
    } catch (e) {
      if (shown.current) setError(asError(e));
    } finally {
      if (shown.current) setBusy(false);
    }
  };
  const step = pairingStep(made, thread.assigned_agent, live, now, !!identified);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Pair {name} with an agent", { name })}
      width="sm"
    >
      <div className="flex flex-col gap-4">
        {made && step === "moved" ? (
          <p role="status">
            {t("{agent} now handles this chat.", { agent: agentName(byId.get(made.agent_id)) })}
          </p>
        ) : made && step === "confirm" ? (
          <>
            <Confirmation agent={agentName(byId.get(made.agent_id))} until={made.expires_at} now={now} />
            <div className="flex">
              <Cancel thread={thread.id} identified done={() => void refresh()} />
            </div>
          </>
        ) : made && step === "waiting" ? (
          <>
            <p>{t("Ask {name} to send exactly this in the same chat. It is shown only now.", { name })}</p>
            <p className="flex flex-wrap items-center gap-1 font-mono text-lg wrap-anywhere">
              {made.code}
              <CopyButton text={made.code} label={t("Copy the pairing code")} />
            </p>
            <p>{replyInstructions(agentName(byId.get(made.agent_id)))}</p>
            <p role="status" className="text-sm text-mute">
              {t("Waiting for {name}. The code works for {n} more minutes.", {
                name,
                n: Math.ceil((made.expires_at - now) / 60_000),
              })}
            </p>
            <div className="flex">
              <Cancel thread={thread.id} done={() => void refresh()} />
            </div>
          </>
        ) : (
          <>
            {step === "ended" && <p role="status">{t("This code is no longer active.")}</p>}
            <p className="text-fg2">
              {t(
                "Give {name} the code and both steps in person or by phone. They have ten minutes to send the code in this chat and reply to it to confirm the change.",
                { name },
              )}
            </p>
            <p className="text-fg2">
              {t("Only this direct chat moves. Group chats keep the agent they have.")}
            </p>
            <Field label={t("Agent for this chat")}>
              <Select
                value={agent}
                placeholder={t("Choose an agent")}
                options={team
                  .filter((a) => a.state === "active" && a.id !== thread.assigned_agent)
                  .map((a) => ({ value: a.id, label: agentName(a) }))}
                onChange={setAgent}
              />
            </Field>
            {error && <ErrorNote error={error} />}
            <div className="flex">
              <Button
                kind="primary"
                busy={busy}
                why={agent ? undefined : t("Choose an agent first")}
                onClick={() => void make()}
              >
                {t("Make a pairing code")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}
