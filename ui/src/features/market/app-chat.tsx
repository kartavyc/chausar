import { Check, MessageSquarePlus } from "lucide-react";
import { useState } from "react";
import type { Agent, RequestedTool } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { works } from "@/features/ai/ask";
import {
  type DraftStore,
  draftStore,
  hasContents,
  needsOriginalWindow,
  park,
  useDraftKey,
} from "@/features/chat/drafts";
import { newChatArea, type NewChatArea } from "@/features/chat/new-draft";
import { matchingTools, sameTool } from "@/features/chat/tool-choice";
import { useToolOptions } from "@/features/chat/use-tool-choice";
import { kinds } from "@/features/permissions/lines";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, SearchField, Select, Waiting } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { go } from "@/shell/router";
import type { WebAccount } from "./app-catalog";

type Props = { server: WebAccount; example?: string };

export function AppChat(props: Props) {
  const supported = useHasAll([
    "agents.list",
    "messages.tool_choices",
    "messages.send",
    "conversations.create",
    "providers.list",
    "providers.choices",
  ]);
  const asleep = useAsleep();
  const ws = useWorkspace().id;
  const agents = useOp("agents.list", {}, { enabled: supported, topics: ["agents"] });
  const [picked, pick] = useState<string>();
  if (!supported) return <p>{t("Update Chausar to choose a tool for chat.")}</p>;
  if (asleep) return <p>{t("Wake this workspace before assigning work.")}</p>;
  if (agents.error) return <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />;
  if (!agents.data) return <Waiting />;
  const team = agents.data.filter((a) => a.workspace_id === ws && a.state === "active" && !a.hidden);
  const agent = picked ? team.find((a) => a.id === picked) : (team.find((a) => a.lead) ?? team[0]);
  return (
    <div className="space-y-3">
      <Field label={t("Choose an agent")}>
        <Select
          value={agent?.id ?? null}
          onChange={pick}
          options={team.map((a) => ({ value: a.id, label: agentName(a) }))}
        />
      </Field>
      {agent ? (
        <Tools {...props} agent={agent} key={agent.id} />
      ) : (
        <p role="status">{t("This agent is no longer available.")}</p>
      )}
    </div>
  );
}

function Tools({ server, agent, example }: Props & { agent: Agent }) {
  const tools = useToolOptions(agent.id, true);
  const providers = useOp("providers.list", {}, { topics: ["providers"] });
  const defaults = useOp("providers.choices", {}, { topics: ["providers"] });
  const [term, search] = useState("");
  const [choice, choose] = useState<RequestedTool>();
  const byId = new Map(server.tools.map((tool) => [tool.access_id, tool]));
  const options = tools.options.filter((o) => o.request.server_id === server.id);
  const shown = matchingTools(options, term);
  const selected = choice && shown.find((o) => sameTool(choice, o.request));
  const provider = agent.provider_id || defaults.data?.default?.provider_id;
  const available = providers.data?.some((p) => (provider ? p.id === provider : p.default) && works(p));
  const error = providers.error ?? defaults.error;
  if (error) return <ErrorNote error={error} />;
  if (tools.failed)
    return (
      <div role="alert">
        {t("Couldn’t check the tool list.")}{" "}
        <Button size="sm" onClick={tools.retry}>
          {t("Try again")}
        </Button>
      </div>
    );
  if (tools.pending || !providers.data || !defaults.data) return <Waiting />;
  if (!options.length)
    return <p role="status">{t("No tools from this account are available to this agent.")}</p>;
  return (
    <>
      {options.length > 6 && (
        <SearchField
          value={term}
          onChange={(v) => {
            search(v);
            choose(undefined);
          }}
          placeholder={t("Find a tool or account")}
        />
      )}
      <div
        role="group"
        aria-label={t("Choose a connected tool")}
        className="max-h-52 overflow-auto rounded-lg border border-line"
      >
        {!shown.length && <p className="p-3">{t("No matches. Try another name or filter.")}</p>}
        {shown.map(({ name, request }) => {
          const tool = byId.get(request.access_id);
          return (
            <button
              type="button"
              key={request.access_id}
              aria-pressed={selected?.request === request}
              onClick={() => choose(request)}
              className="flex w-full flex-col gap-1 p-3 text-left text-sm wrap-anywhere hover:bg-hover aria-pressed:bg-accent-soft aria-pressed:text-accent-text"
            >
              <span className="flex items-center gap-2">
                <bdi className="font-medium">{name}</bdi>
                {selected?.request === request && <Check size={15} aria-hidden />}
              </span>
              <span>
                {tool?.classified ? t(kinds[request.effect]) : t("Counts as sending until you choose.")}
              </span>
              {selected?.request === request && !!tool?.description && (
                <span className="text-fg2">
                  {t("From the service")} · <bdi>{cleanText(tool.description).slice(0, 320)}</bdi>
                </span>
              )}
            </button>
          );
        })}
      </div>
      {!available ? (
        <Button onClick={() => go("/settings/ai")}>{t("Connect an AI")}</Button>
      ) : selected ? (
        <Draft
          key={selected.request.access_id}
          request={selected.request}
          area={agent.lead ? "new" : newChatArea([agent.id])}
          example={example}
        />
      ) : (
        <p className="text-sm text-fg2">
          {t("Choose a tool for an editable chat draft. Nothing is sent yet.")}
        </p>
      )}
    </>
  );
}

// Hand the normal composer only the engine-approved identity and an optional
// Chausar example. It rechecks the account, definition and effect before send.
function Draft({ request, example, area }: { request: RequestedTool; example?: string; area: NewChatArea }) {
  const key = useDraftKey(area);
  const [conflict, setConflict] = useState<ReturnType<DraftStore["get"]>>();
  const [busy, setBusy] = useState(false);
  function open() {
    const source = draftStore(key);
    if (!conflict) source.refresh?.();
    const draft = source.get();
    if (needsOriginalWindow(draft) || window.__CHAUSAR_SCREEN__) {
      setBusy(true);
      return;
    }
    if (hasContents(draft) || draft.choice) {
      if (draft !== conflict) return setConflict(draft);
      park(source);
    }
    source.set((d) => ({ ...d, tool: request, text: example ?? "" }));
    go("/chat/new?with=" + encodeURIComponent(request.agent_id));
  }
  return (
    <div className="sticky bottom-0 space-y-2 border-t border-line bg-surface py-2">
      {busy ? (
        <>
          <p role="status">{t("Finish or review the draft in New chat first.")}</p>
          <Button onClick={() => go("/chat/new")}>{t("Review current draft")}</Button>
        </>
      ) : (
        <>
          {conflict && (
            <p role="status">
              {t("New chat already has a draft. You can set it aside before starting this one.")}
            </p>
          )}
          <Button icon={MessageSquarePlus} kind="primary" onClick={open}>
            {conflict ? t("Set aside and start draft") : t("Try in chat")}
          </Button>
        </>
      )}
    </div>
  );
}
