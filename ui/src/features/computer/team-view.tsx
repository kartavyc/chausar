import { useEffect, useRef, useState } from "react";
import { asError, useAction, useCall, EngineError, type Output } from "@/engine";
import { cleanName, cleanText } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { newChatArea } from "@/features/chat/new-draft";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Select, Textarea } from "@/kit";
import { go } from "@/shell/router";

type Task = { agent_id: string; seconds: number; purpose: string };
type Review = { task: Task; name: string; revision: string };
export type Sharing = Output<"computer.sessions"> & {
  team_view_available?: boolean;
  last_view_end?: string | null;
  window_problem?: string | null;
};
export type View = NonNullable<Sharing["view"]> & { team?: Review | null; reviewed_window?: string | null };

export function TeamRequest({ disabled }: { disabled: boolean }) {
  const { team, query } = useAgents();
  const [chosen, choose] = useState<string | null>(null);
  const [seconds, duration] = useState("60");
  const [purpose, describe] = useState("");
  const request = useAction("computer.view_request", { quiet: true });
  const agents = team.filter((a) => a.state === "active");
  if (query.error) return <ErrorNote error={query.error} />;
  if (!agents.length) return null;
  const agent = agents.find((a) => a.id === chosen);
  const busy = disabled || request.isPending;
  return (
    <details className="space-y-3">
      <summary className="cursor-pointer font-medium">{t("Ask about a window for a team task")}</summary>
      <p className="text-fg2">
        {t("Only this paired device gets the picture. You can draft a note for the agent afterwards.")}
      </p>
      <div className="flex flex-wrap gap-3">
        <Field label={t("Team agent")}>
          <Select
            value={agent?.id ?? null}
            disabled={busy}
            options={agents.map((a) => ({ value: a.id, label: cleanName(a.name), hint: a.id }))}
            onChange={choose}
          />
        </Field>
        <Field label={t("Time from request")}>
          <Select
            value={seconds}
            disabled={busy}
            options={[
              { value: "30", label: t("30 seconds") },
              { value: "60", label: t("60 seconds") },
            ]}
            onChange={duration}
          />
        </Field>
      </div>
      <Field label={t("Reason shown to the host")}>
        <Input value={purpose} disabled={busy} maxLength={180} onChange={(e) => describe(e.target.value)} />
      </Field>
      <Button
        disabled={!agent || busy || !cleanText(purpose)}
        busy={request.isPending}
        onClick={() => {
          if (!agent) return;
          const task = { agent_id: agent.id, seconds: Number(seconds), purpose: cleanText(purpose) };
          const input = { live: false, task };
          request.mutate(input);
        }}
      >
        {t("Request one window picture")}
      </Button>
      {request.error && <ErrorNote error={request.error} />}
    </details>
  );
}

export function TeamDetails({ review }: { review: Review }) {
  const { name, task } = review;
  return (
    <div className="space-y-1 break-words">
      <p className="font-medium">
        {t("Team agent")} · <bdi>{cleanName(name)}</bdi>
      </p>
      <p className="break-all font-mono text-xs text-fg2">{task.agent_id}</p>
      <p>
        {t("Reason from the paired device")} · <bdi>{cleanText(task.purpose)}</bdi>
      </p>
      <p>{t("Only the paired owner gets this picture. The agent gets no picture or control.")}</p>
      <p>
        {t("One window, one picture. Sharing ends {seconds} seconds after the request.", {
          seconds: String(task.seconds),
        })}
      </p>
    </div>
  );
}

// Only words the viewer types reach a separate, unsent chat draft. Never
// copy pixels, host metadata or the other device's reason into a prompt.
export function TeamNote({
  id,
  review,
  onSamePage,
}: {
  id: string;
  review: Review;
  onSamePage: () => boolean;
}) {
  const { lead, byId } = useAgents();
  const { agent_id } = review.task;
  const offer = useOfferDraft(newChatArea([agent_id], lead?.id));
  const call = useCall();
  const [note, edit] = useState("");
  const [busy, wait] = useState(false);
  const [error, fail] = useState<EngineError>();
  const here = useRef(false);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  async function draft() {
    if (busy || !note.trim() || !here.current) return;
    wait(true);
    try {
      const agent = await call("agents.get", { id: agent_id });
      if (!here.current) return;
      if (
        agent.copy_revision !== review.revision ||
        agent.id !== agent_id ||
        agent.state !== "active" ||
        agent.hidden
      ) {
        throw new EngineError({ code: "conflict", message: t("The agent changed. Request a new picture.") });
      }
      await call("computer.view_end", { id });
      if (!onSamePage()) return;
      offer(note.trim(), { review: true });
      go("/chat/new?with=" + encodeURIComponent(agent_id));
    } catch (e) {
      fail(asError(e));
    } finally {
      wait(false);
    }
  }
  return (
    <div className="space-y-2">
      <Field label={t("Note for {name}", { name: cleanName(review.name) })}>
        <Textarea value={note} disabled={busy} onChange={(e) => edit(e.target.value)} />
      </Field>
      <p className="text-fg2">
        {t("Leave out private details. Only your note goes to the draft. Review it before sending.")}
      </p>
      <Button disabled={!byId.has(agent_id) || !note.trim()} busy={busy} onClick={() => void draft()}>
        {t("Stop sharing and review note")}
      </Button>
      {error && <ErrorNote error={error} />}
    </div>
  );
}
