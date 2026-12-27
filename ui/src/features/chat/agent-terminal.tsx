import { useState } from "react";
import { EngineError, useCall, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { CreateFolder } from "@/features/files/agent-files";
import {
  agentRoot,
  agentSession,
  directAgent,
  sessionTitle,
  useAgentTerminal,
  useFolderAction,
} from "@/features/files/agent-scope";
import { useSessions } from "@/features/files/sessions";
import { Pane, sessionChoices } from "@/features/files/terminal";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Select, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { usePath } from "@/shell/router";

export default function AgentTerminal({ id }: PanelProps) {
  const chat = usePath("/chat/:id")?.id;
  const allowed = useAgentTerminal();
  const ws = useWorkspace();
  const conversation = useOp(
    "conversations.get",
    { id: chat ?? "" },
    { enabled: allowed && !!chat, topics: ["messages", "runs", "agents"] },
  );
  const here = allowed && !!chat && !conversation.error && directAgent(conversation.data, chat, ws.id) === id;
  const agent = useOp("agents.get", { id }, { enabled: here });
  const dir = here && !agent.error && agentRoot(agent.data, id, ws.id);
  const failed = conversation.error ? conversation : agent.error ? agent : undefined;
  return (
    <Panel
      flush
      title={dir ? t("Terminal for {name}", { name: agentName(agent.data) }) : t("Agent terminal")}
      tabTitle={dir ? t("Agent terminal") : null}
    >
      {dir ? (
        <Sessions key={JSON.stringify([ws.id, chat, id, dir])} chat={chat} id={id} dir={dir} />
      ) : allowed && chat && failed?.error ? (
        <ErrorNote className="p-4" error={failed.error} onRetry={() => void failed.refetch()} />
      ) : allowed && chat && (conversation.isPending || (here && agent.isPending)) ? (
        <Waiting />
      ) : (
        <Empty title={t("This terminal is unavailable here.")}>
          {t("Open a direct chat with an active agent.")}
        </Empty>
      )}
    </Panel>
  );
}

function Sessions({ id, chat, dir }: { id: string; chat: string; dir: string }) {
  const ws = useWorkspace();
  const { sessions, recent } = useSessions();
  const list = sessions.filter((s) => agentSession(s, dir, id));
  const tab = usePanelNotes();
  const [selected, select] = useState(() => (tab?.notes?.folder === dir ? tab.notes.selection : undefined));
  const choose = (id: string) => {
    select(id);
    tab?.save({ folder: dir, selection: id });
  };
  const current = list.find((s) => s.id === selected);
  const call = useCall();
  const open = useFolderAction(id, dir, chat, () =>
    call("terminals.open", { cwd: dir, title: sessionTitle(dir, id), cols: 80, rows: 24 }),
  );
  return (
    <section aria-label={t("Agent terminal")} className="flex h-full min-h-0 flex-col bg-surface">
      <div className="space-y-2 overflow-y-auto border-b border-line p-3">
        <p className="text-sm wrap-anywhere">
          <bdi>{ws.name}</bdi> · <bdi>{dir}</bdi>
        </p>
        <p className="text-sm text-fg2">
          {t(
            "Commands run as you on the computer running Chausar. They can reach beyond this folder. Hiding the panel keeps the terminal running.",
          )}
        </p>
        <Button
          className="h-auto min-h-8 max-w-full whitespace-normal wrap-anywhere"
          busy={open.isPending}
          disabled={recent.isPending || !!recent.error}
          onClick={() =>
            open.mutate(undefined, {
              onSuccess: (s) => {
                void recent.refetch();
                choose(s.id);
              },
            })
          }
        >
          {t("Open a terminal in {folder}", { folder: dir })}
        </Button>
        {open.error && <ErrorNote error={open.error} />}
        {open.error instanceof EngineError && open.error.code === "not_found" && (
          <CreateFolder id={id} chat={chat} dir={dir} done={open.reset} />
        )}
      </div>
      {recent.error ? (
        <ErrorNote className="p-3" error={recent.error} onRetry={() => void recent.refetch()} />
      ) : recent.isPending || (!current && recent.isFetching) ? (
        <Waiting />
      ) : current ? (
        <Pane key={current.id} current={current} sessions={list} change={choose} label={t("Session")} />
      ) : (
        <div className="space-y-2 p-3">
          {selected && <p role="alert">{t("That session is no longer listed. Choose one below.")}</p>}
          {list.length ? (
            <Select
              label={t("Session")}
              placeholder={t("Session")}
              value=""
              onChange={choose}
              options={sessionChoices(list)}
            />
          ) : (
            <p className="text-sm text-fg2">{t("No terminal sessions yet.")}</p>
          )}
        </div>
      )}
    </section>
  );
}
