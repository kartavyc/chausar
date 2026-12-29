import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { type EngineError, opQuery, useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Waiting, toast } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { closePanel, Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { MessagingMemoryEntry } from "./messaging-memory";
import { FollowUps } from "./follow-ups";
import { useCan } from "@/shell/role";
import { ChannelMemory } from "./channel-memory";
import {
  channelMemoryTarget,
  channelSettingsTarget,
  useChannelMemoryAccess,
  useChannelSettingsAccess,
} from "./channel-settings-entry";
import { EditChannelSettings, type TeamChatSettings } from "./channel-settings-editor";
import { usePanelChat } from "./side-panel-chat";
import { threadChannel } from "./thread-list";

const topics = ["agents", "devices", "workspaces"];

export default function ChannelSettingsPanel({ id }: PanelProps) {
  const workspace = useWorkspace().id;
  const current = usePanelChat();
  const [follow, showFollow] = useState(false);
  const can = useCan();
  const allowed = useChannelSettingsAccess();
  const memory = useChannelMemoryAccess();
  const enabled = (allowed || memory) && !!current;
  const anchor = useOp("conversations.get", { id: current ?? "" }, { enabled, topics });
  const chat = anchor.error ? undefined : anchor.data;
  const settingsMatch = chat && allowed && channelSettingsTarget(chat, current, workspace) === id;
  const memoryMatch = chat && memory && channelMemoryTarget(chat, current, workspace) === id;
  const matches = settingsMatch || memoryMatch;
  const main = useOp("conversations.get", { id }, { enabled: !!settingsMatch && current !== id, topics });
  const root = current === id ? chat : main.error ? undefined : main.data;
  const title = t("Team chat settings");
  const unavailable = <Empty title={t("Team chat settings are unavailable here.")} />;
  const failure = anchor.error ? anchor : matches && current !== id && main.error ? main : undefined;
  let body = <Waiting />;
  if (!enabled || (chat && !matches)) body = unavailable;
  else if (failure?.error)
    body = ["not_found", "denied"].includes(failure.error.code) ? (
      unavailable
    ) : (
      <ErrorNote error={failure.error} onRetry={() => void failure.refetch()} />
    );
  else if (matches && root)
    body =
      root.workspace_id === workspace &&
      root.id === id &&
      !root.channel_id &&
      threadChannel(root) === id &&
      root.state !== "archived" ? (
        <>
          {settingsMatch && (
            <Settings id={id} refreshing={anchor.isFetching || (current !== id && main.isFetching)} />
          )}
          {memoryMatch && (
            <>
              <ChannelMemory chat={root} />
              <div className="mt-4 flex flex-wrap gap-2">
                <MessagingMemoryEntry id={root.id} />
                {can("routines.save") && can("routines.list") && can("routines.get") && (
                  <>
                    <Button size="sm" onClick={() => showFollow(true)}>
                      {t("Follow-ups in this chat")}
                    </Button>
                    {follow && <FollowUps c={root} close={() => showFollow(false)} />}
                  </>
                )}
              </div>
            </>
          )}
        </>
      ) : (
        unavailable
      );
  return (
    <Panel title={title} tabTitle={title}>
      {body}
    </Panel>
  );
}

function Settings({ id, refreshing }: { id: string; refreshing: boolean }) {
  const options = opQuery(useEngine(), useWorkspace().id, "conversations.channel", { id }, topics);
  const query = useQuery<TeamChatSettings, EngineError>({ ...options, refetchOnMount: "always" });
  const tools = usePanelNotes();
  if (query.error)
    return ["not_found", "denied", "invalid_input"].includes(query.error.code) ? (
      <Empty title={t("Team chat settings are unavailable here.")} />
    ) : (
      <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
    );
  if (!query.isFetchedAfterMount || !query.data) return <Waiting />;
  if (query.data.id !== id) return <Empty title={t("Team chat settings are unavailable here.")} />;
  return (
    <SettingsDraft
      current={query.data}
      refreshing={refreshing || query.isFetching}
      reload={async () => {
        const updated = await query.refetch();
        return !updated.error && updated.data?.id === id ? updated.data : undefined;
      }}
      close={tools?.close ?? closePanel}
      queryKey={options.queryKey}
    />
  );
}

function SettingsDraft({
  current,
  refreshing,
  reload,
  close,
  queryKey,
}: {
  current: TeamChatSettings;
  refreshing: boolean;
  reload: () => Promise<TeamChatSettings | undefined>;
  close: () => void;
  queryKey: readonly [string, string | null, { id: string }];
}) {
  const client = useQueryClient();
  const [initial, setInitial] = useState(current);
  const [reloads, countReload] = useState(0);
  return (
    <EditChannelSettings
      key={initial.revision + ":" + reloads}
      initial={initial}
      current={current}
      refreshing={refreshing}
      reload={() => {
        void reload().then((latest) => {
          if (latest) {
            setInitial(latest);
            countReload((n) => n + 1);
          }
        });
      }}
      close={close}
      onSaved={(settings) => {
        // An independently fetched newer revision must remain visible.
        client.setQueryData<TeamChatSettings>(queryKey, (cached) =>
          cached?.revision === initial.revision ? settings : cached,
        );
        setInitial(settings);
        toast(t("Saved"));
      }}
    >
      {(fields, actions) => (
        <>
          <p className="mb-4 text-sm text-fg2">
            {t("These settings apply to the main chat and its discussions.")}
          </p>
          {fields}
          <div className="mt-4 flex flex-wrap items-center gap-2">{actions}</div>
        </>
      )}
    </EditChannelSettings>
  );
}
