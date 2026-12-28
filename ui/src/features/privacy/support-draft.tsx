import { useEffect, useRef, useState } from "react";
import type { Agent, Me } from "@/contracts";
import { useEngine, useOp, useStatus } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { newChatArea } from "@/features/chat/new-draft";
import { t } from "@/i18n";
import { Button, Select, Waiting } from "@/kit";
import { agentAccess } from "@/shell/role";
import { go } from "@/shell/router";

function eligible(agent: Agent, workspace: string, owner: Me) {
  return (
    agent.workspace_id === workspace &&
    agent.state === "active" &&
    !agent.hidden &&
    agentAccess(owner, [agent.id], "chat")
  );
}

export function SupportDraft({
  owner,
  workspace,
  rows,
}: {
  owner: Me;
  workspace: string;
  rows: [string, string][];
}) {
  const [picked, pick] = useState("");
  const [busy, wait] = useState(false);
  const [error, fail] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const engine = useEngine();
  const status = useStatus();
  const agents = useOp("agents.list", { include_archived: true });
  const choices = (agents.data ?? []).filter((agent) => eligible(agent, workspace, owner));
  const chosen = choices.find((agent) => agent.id === picked);
  const area = newChatArea(picked ? [picked] : [], agents.data?.find((agent) => agent.lead)?.id);
  const offer = useOfferDraft(area);

  useEffect(() => () => pending.current?.abort(), []);

  async function review() {
    if (!chosen || agents.isFetching || agents.isError || pending.current || engine.getStatus() !== status)
      return;
    const request = new AbortController();
    pending.current = request;
    wait(true);
    fail(false);
    try {
      const options = { workspace, signal: request.signal };
      const [me, roster] = await Promise.all([
        engine.call("people.me", {}, options),
        engine.call("agents.list", { include_archived: true }, options),
      ]);
      if (request.signal.aborted) return;
      const current = roster.find((agent) => agent.id === chosen.id);
      if (
        engine.getStatus() !== status ||
        me.role !== "owner" ||
        (me.device_id ?? null) !== (owner.device_id ?? null) ||
        (me.workspaces && !me.workspaces.includes(workspace)) ||
        !current ||
        !eligible(current, workspace, me) ||
        current.name !== chosen.name ||
        newChatArea([current.id], roster.find((agent) => agent.lead)?.id) !== area
      ) {
        fail(true);
        void agents.refetch();
        return;
      }
      const words = [
        t("Please help me understand these Chausar diagnostics."),
        ...rows.map((row) => row.join(" · ")),
      ];
      offer(words.join("\n"), { review: true });
      go("/chat/new?with=" + encodeURIComponent(current.id));
    } catch {
      if (!request.signal.aborted) fail(true);
    } finally {
      pending.current = null;
      if (!request.signal.aborted) wait(false);
    }
  }

  return (
    <div className="mt-3 space-y-3 rounded-lg border border-line p-3">
      <p className="text-sm text-fg2">
        {t(
          "Choose an agent, then review and add the diagnostic results above to a chat draft. You choose whether to send it.",
        )}
      </p>
      {agents.isPending ? (
        <Waiting rows={1} />
      ) : agents.isError ? (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert" className="text-sm text-fail">
            {t("Could not load agents.")}
          </p>
          <Button size="sm" onClick={() => void agents.refetch()}>
            {t("Try again")}
          </Button>
        </div>
      ) : choices.length ? (
        <div className="flex flex-wrap gap-2">
          <Select
            label={t("Choose an agent")}
            placeholder={t("Choose an agent")}
            value={chosen?.id ?? ""}
            disabled={busy}
            onChange={(id) => {
              pick(id);
              fail(false);
            }}
            options={choices.map((agent) => ({ value: agent.id, label: agentName(agent) }))}
          />
          <Button disabled={!chosen || agents.isFetching} busy={busy} onClick={() => void review()}>
            {t("Review chat draft")}
          </Button>
        </div>
      ) : (
        <p className="text-sm text-fg2">{t("No agents can receive a draft in this workspace.")}</p>
      )}
      {error && (
        <p role="alert" className="text-sm text-fail">
          {t("Could not open the draft. Check the selected agent and try again.")}
        </p>
      )}
    </div>
  );
}
