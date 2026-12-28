import { useState } from "react";
import type { ThreadView } from "@/contracts";
import { useAction } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Select, Textarea } from "@/kit";

type Channel = NonNullable<ThreadView["slack_channel"]>;
type Listen = Channel["policy"]["listen"];
const INHERIT = "inherit";
const NONE = "none";

function modeLabel(mode: Listen) {
  if (mode === "off") return t("Off");
  return mode === "all" ? t("Every message") : t("Mentions only");
}

function botLabel(name: string, inherited: boolean) {
  return inherited ? t("Account default ({name})", { name }) : t("Channel bot ({name})", { name });
}

function SavedBot({ channel }: { channel: Channel }) {
  const { team } = useAgents();
  const id = channel.policy.agent_id ?? channel.default_agent_id;
  const bot = team.find((agent) => agent.id === id && agent.state === "active");
  if (!id) return <span>{t("No default bot")}</span>;
  return bot && <span>{botLabel(agentName(bot), !channel.policy.agent_id)}</span>;
}

export function SlackChannelSettings({ view }: { view: ThreadView }) {
  const [open, setOpen] = useState(false);
  const channel = view.slack_channel;
  if (!channel || !view.thread.group_chat || view.thread.channel !== "slack") return null;
  const bot = channel.policy.agent_id ?? channel.default_agent_id;
  const listening =
    channel.default_listen === "off" || (channel.configured && !bot)
      ? "off"
      : channel.policy.listen === INHERIT
        ? channel.default_listen
        : channel.policy.listen;
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Slack channel settings")}
      </Button>
      <div className="flex flex-wrap gap-x-2 wrap-anywhere text-xs text-mute">
        {channel.configured && <SavedBot channel={channel} />}
        <span>{modeLabel(listening)}</span>
      </div>
      {channel.configured && bot && bot !== view.thread.assigned_agent && listening !== "off" && (
        <p className="text-xs text-mute">
          {t("Assign this thread to the channel bot before turning on drafts.")}
        </p>
      )}
      {open && (
        <Dialog
          open
          title={t("Slack channel settings")}
          about={t("Slack channel {id}", { id: channel.channel_id })}
          onOpenChange={(next) => setOpen(next)}
        >
          <SlackChannelForm
            threadId={view.thread.id}
            channel={channel}
            revision={view.reply_revision}
            close={() => setOpen(false)}
          />
        </Dialog>
      )}
    </div>
  );
}

export function SlackChannelForm({
  threadId,
  channel,
  revision,
  close,
}: {
  threadId: string;
  channel: Channel;
  revision: string;
  close: () => void;
}) {
  const { team } = useAgents();
  // Never apply edits to a new revision just because a live update arrived.
  const [initial] = useState({ threadId, channelRevision: channel.revision, revision });
  const [defaultId, setDefault] = useState(channel.default_agent_id ?? NONE);
  const [agent, setAgent] = useState(channel.policy.agent_id ?? INHERIT);
  const [listen, setListen] = useState<Listen>(channel.policy.listen);
  const [guidance, setGuidance] = useState(channel.policy.guidance);
  const save = useAction("inbox.slack_channel_save", { quiet: true, onSuccess: close });
  const bots = team.filter((a) => a.state === "active").map((a) => ({ value: a.id, label: agentName(a) }));
  const stale =
    threadId !== initial.threadId ||
    channel.revision !== initial.channelRevision ||
    revision !== initial.revision;
  const disabled = save.isPending || stale;
  const missing =
    (defaultId !== NONE && !bots.some((b) => b.value === defaultId)) ||
    (agent !== INHERIT && !bots.some((b) => b.value === agent));
  const selected = bots.find((b) => b.value === (agent === INHERIT ? defaultId : agent));
  const blocked = channel.default_listen === "off";
  const why = stale
    ? t("The conversation changed. Reopen channel settings to review it.")
    : missing
      ? t("Choose an active bot or remove the unavailable bot.")
      : undefined;
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (disabled || why) return;
        save.mutate({
          thread_id: threadId,
          revision: channel.revision,
          reply_revision: revision,
          default_agent_id: defaultId === NONE ? null : defaultId,
          policy: { agent_id: agent === INHERIT ? null : agent, listen, guidance },
        });
      }}
    >
      <Field
        label={t("Default bot for this Slack account")}
        hint={t(
          "Changing the default moves only channels set to follow it. Channels with a specific bot keep it.",
        )}
      >
        <Select
          disabled={disabled}
          options={[{ value: NONE, label: t("No default bot") }, ...bots]}
          value={defaultId}
          onChange={setDefault}
        />
      </Field>
      <Field
        label={t("Bot for this channel")}
        hint={
          <span role="status">
            {selected
              ? botLabel(selected.label, agent === INHERIT)
              : !missing &&
                t(
                  "Listening pauses until you choose a bot. The channel keeps its guidance and listening setting.",
                )}
          </span>
        }
      >
        <Select
          disabled={disabled}
          options={[{ value: INHERIT, label: t("Follow the account default") }, ...bots]}
          value={agent}
          onChange={setAgent}
        />
      </Field>
      <Field
        label={t("Listen to")}
        hint={blocked ? t("This Slack account has group listening turned off.") : undefined}
      >
        <Select<Listen>
          disabled={disabled || blocked}
          options={[
            {
              value: INHERIT,
              label: t("Account default ({mode})", { mode: modeLabel(channel.default_listen) }),
            },
            { value: "all", label: modeLabel("all") },
            { value: "mentions", label: modeLabel("mentions") },
            { value: "off", label: modeLabel("off") },
          ]}
          value={listen}
          onChange={setListen}
        />
      </Field>
      <Field
        label={t("Channel guidance")}
        optional
        hint={t(
          "Give background for draft replies. Leave this blank to remove it. Guidance cannot grant permission.",
        )}
      >
        <Textarea
          disabled={disabled}
          maxLength={4000}
          value={guidance}
          onChange={(e) => setGuidance(e.target.value)}
        />
      </Field>
      <p className="text-sm text-mute">
        {t(
          "Guidance stays in this channel when the bot changes. Turn on drafts separately for each thread after a bot or listening change. Nothing is sent automatically.",
        )}
      </p>
      {save.error && <ErrorNote error={save.error} />}
      {why && (
        <p role="alert" className="text-sm text-fail">
          {why}
        </p>
      )}
      <div className="flex gap-2">
        <Button kind="primary" type="submit" busy={save.isPending} disabled={!!why}>
          {t("Save")}
        </Button>
        <Button kind="ghost" onClick={close} disabled={save.isPending}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
