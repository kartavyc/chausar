import { useQuery } from "@tanstack/react-query";
import { GitBranch } from "lucide-react";
import { useState } from "react";
import type { Agent, Me } from "@/contracts";
import { type EngineError, opQuery, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Load, Row, Section, StateLabel, Time, type StateWords } from "@/kit";
import { agentAccess, may } from "@/shell/role";
import { readChatIndex, sideChatRows, type SideChatFilter } from "./side-chat-data";

const reads = ["conversations.list", "conversations.get", "messages.list"] as const;
const readTopics = ["agents", "devices", "workspaces", "privacy"];
const chatWords: StateWords = { open: ["quiet", "Open for replies"] };
const visibleRows = 12;

export function useSideChatReader() {
  const workspace = useWorkspace().id;
  const supported = useHasAll(reads);
  const online = useStatus().state === "online";
  const reader = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const me = online && !reader.error ? reader.data : undefined;
  return supported &&
    me &&
    (!me.workspaces || me.workspaces.includes(workspace)) &&
    reads.every((op) => may(me, op))
    ? me
    : undefined;
}

export function SideChatList({
  reader,
  search,
  agent,
  filter,
  byId,
}: {
  reader: Me;
  search: string;
  agent?: string;
  filter: SideChatFilter | "all";
  byId: ReadonlyMap<string, Agent>;
}) {
  const workspace = useWorkspace().id;
  const engine = useEngine();
  const [expanded, expand] = useState(false);
  const list = opQuery(engine, workspace, "conversations.list", {}, readTopics);
  const query = useQuery<Awaited<ReturnType<typeof readChatIndex>>, EngineError>({
    queryKey: ["work.side-chats", workspace, reader.device_id, reader.role, reader.agents],
    meta: list.meta,
    queryFn: ({ signal }) =>
      readChatIndex(workspace, (input) =>
        opQuery(engine, workspace, "conversations.list", input).queryFn({ signal }),
      ),
  });
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  return (
    <Load query={query}>
      {(index) => {
        const rows = sideChatRows(
          index,
          { search, agent, filter: filter === "all" ? "side_chats" : filter },
          (ids) => agentAccess(reader, ids, "view"),
          (id) => agentName(byId.get(id)),
        );
        if (!rows.length && filter === "all") return null;
        return (
          <Section title={t("Side chats")} aside={<span className="nums">{rows.length}</span>}>
            {rows.length ? (
              <List>
                {(expanded ? rows : rows.slice(0, visibleRows)).map((row) => (
                  <Row
                    key={row.id}
                    stack
                    to={row.to}
                    lead={<GitBranch size={16} className="text-mute" aria-hidden />}
                    title={<bdi>{row.title}</bdi>}
                    sub={[...row.names, row.sourceTitle].filter(Boolean).join(" · ")}
                    meta={
                      <>
                        <StateLabel state={row.state} words={chatWords} />
                        <Time at={row.lastAt} />
                      </>
                    }
                  />
                ))}
              </List>
            ) : (
              <p className="text-sm text-mute">{t("No matching side chats")}</p>
            )}
            {!expanded && rows.length > visibleRows && (
              <Button kind="ghost" size="sm" className="mt-1" onClick={() => expand(true)}>
                {t("Show all {n}", { n: rows.length })}
              </Button>
            )}
          </Section>
        );
      }}
    </Load>
  );
}
