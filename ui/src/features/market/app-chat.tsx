import { Check } from "lucide-react";
import { useState } from "react";
import type { Agent, McpServer, RequestedTool } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { works } from "@/features/ai/ask";
import { Draft } from "./launch-draft";
import { newChatArea } from "@/features/chat/new-draft";
import { matchingTools, sameTool } from "@/features/chat/tool-choice";
import { useToolOptions } from "@/features/chat/use-tool-choice";
import { kinds } from "@/features/permissions/lines";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, SearchField, Select, Waiting } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { go } from "@/shell/router";

type Props = { server: McpServer; example?: string };

// An owner can inspect what the last check returned even if AI setup is
// unfinished or the selected agent has no permission to use this account.
export function AppChat(props: Props) {
  const { server } = props;
  const [open, setOpen] = useState(false);
  const [term, search] = useState("");
  const words = term.trim().toLowerCase().split(/\s+/);
  const shown = open
    ? server.tools.filter((tool) => {
        const name = cleanText(tool.name).toLowerCase();
        return words.every((word) => name.includes(word));
      })
    : [];
  return (
    <>
      <details className="space-y-2 text-sm" onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary className="cursor-pointer font-medium">
          {t("Tools from the last check")} · {tn(server.tools.length, "1 tool listed", "{n} tools listed")}
        </summary>
        {open && (
          <>
            <p className="text-fg2">
              {t("This list comes from the service. Check which tools your agent can use below.")}
            </p>
            {server.tools.length > 6 && (
              <SearchField placeholder={t("Search tools")} value={term} onChange={search} />
            )}
            <ul tabIndex={0} className="max-h-48 divide-y divide-line overflow-auto wrap-anywhere">
              {shown.map((tool) => (
                <li key={tool.tool} className="py-2">
                  <bdi className="font-medium">{cleanText(tool.name)}</bdi>
                  <span className="block text-fg2">
                    {tool.classified ? t(kinds[tool.effect]) : t("Counts as sending until you choose.")}
                  </span>
                  {tool.description && (
                    <span className="block">
                      {t("From the service")} · <bdi>{cleanText(tool.description).slice(0, 320)}</bdi>
                    </span>
                  )}
                </li>
              ))}
              {!shown.length && <li>{t("No matches. Try another name or filter.")}</li>}
            </ul>
          </>
        )}
      </details>
      <ChatChoice {...props} />
    </>
  );
}

function ChatChoice(props: Props) {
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
  const options = tools.options.filter(({ request }) => {
    const tool = byId.get(request.access_id);
    return (
      request.server_id === server.id &&
      request.agent_id === agent.id &&
      tool?.tool === request.tool &&
      tool.effect === request.effect
    );
  });
  const shown = matchingTools(options, term);
  const selected = choice && shown.find((o) => sameTool(choice, o.request));
  const provider = agent.provider_id || defaults.data?.default?.provider_id;
  const available = providers.data?.some((p) => (provider ? p.id === provider : p.default) && works(p));
  const error = providers.error ?? defaults.error;
  if (error)
    return (
      <ErrorNote
        error={error}
        onRetry={() => {
          void providers.refetch();
          void defaults.refetch();
        }}
      />
    );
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
      {(options.length > 6 || !!term) && (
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
      {choice && !selected && (
        <p role="status">{t("This tool changed or is no longer available. Choose again.")}</p>
      )}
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
