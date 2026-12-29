import { useState } from "react";
import { MessagesSquare } from "lucide-react";
import type { DiscordAccess as Grant, DiscordBot as Bot, DiscordDecision as Decision } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, IconButton, Load, Section, Select } from "@/kit";

const listOp = "inbox.discord_access";
const modeOp = "inbox.discord_access_mode";
const decideOp = "inbox.discord_access_decide";

export function DiscordAccessEntry({ narrow }: { narrow: boolean }) {
  const [open, setOpen] = useState(false);
  const supported = useHasAll([listOp, modeOp, decideOp]);
  const { data: me, error } = useOp("people.me", {}, { topics: ["devices"] });
  const online = useStatus().state === "online";
  const workspace = useWorkspace().id;
  if (!supported || !online || error || me?.host_owner !== true) return null;
  return (
    <>
      {narrow ? (
        <IconButton icon={MessagesSquare} label={t("Discord access")} onClick={() => setOpen(true)} />
      ) : (
        <Button onClick={() => setOpen(true)}>{t("Discord access")}</Button>
      )}
      {open && <DiscordAccess key={workspace} close={() => setOpen(false)} />}
    </>
  );
}

function DiscordAccess({ close }: { close: () => void }) {
  const bots = useOp(listOp, {}, { topics: ["discord_access", "connections", "agents", "inbox"] });
  const { team, byId } = useAgents();
  const changeMode = useAction(modeOp, { quiet: true, onSuccess: () => void bots.refetch() });
  const decide = useAction(decideOp, { quiet: true, onSuccess: () => void bots.refetch() });
  const [agent, setAgent] = useState<Record<string, string>>({});
  const busy = bots.isFetching || changeMode.isPending || decide.isPending;
  const error = changeMode.error ?? decide.error;
  function choose(bot: Bot, grant: Grant, decision: Decision) {
    changeMode.reset();
    decide.mutate({ connection_id: bot.connection_id, grant_id: grant.id, scope: grant.scope, decision });
  }
  return (
    <Dialog open onOpenChange={(open) => !open && close()} title={t("Discord access")}>
      <p className="mb-4 text-fg2">
        {t(
          "To request access, the sender must write ‘chausar allow review’ in a direct message to the bot, or mention the bot followed by those words in a server channel. The sender can write ‘chausar stop’ the same way to withdraw access.",
        )}
      </p>
      {error && (
        <ErrorNote
          error={error}
          onRetry={() => {
            changeMode.reset();
            decide.reset();
            void bots.refetch();
          }}
        />
      )}
      <Load query={bots}>
        {(rows) =>
          rows.length ? (
            <div className="space-y-4">
              {rows.map((bot) => (
                <Section key={bot.connection_id} title={bot.label}>
                  <div className="space-y-3">
                    <p className="text-fg2">
                      {bot.enabled
                        ? t(
                            "Listening for direct messages and server mentions. Each sender and place needs approval.",
                          )
                        : t("Enabling scoped access replaces channel polling for this bot.")}
                    </p>
                    <Button
                      disabled={busy}
                      onClick={() => {
                        decide.reset();
                        changeMode.mutate({
                          connection_id: bot.connection_id,
                          revision: bot.revision,
                          enabled: !bot.enabled,
                        });
                      }}
                    >
                      {bot.enabled ? t("Turn off Discord listening") : t("Enable scoped Discord listening")}
                    </Button>
                    {bot.enabled && bot.grants.length === 0 && <p>{t("No Discord access requests yet.")}</p>}
                    {bot.grants.map((grant) => {
                      const selected = agent[grant.id] ?? "";
                      return (
                        <div key={grant.id} className="space-y-2 border-t border-line pt-3">
                          <Facts
                            rows={[
                              [t("Discord sender ID"), grant.scope.sender_id],
                              [t("Discord channel ID"), grant.scope.channel_id],
                              [t("Discord server"), grant.scope.guild_id ?? t("Direct message")],
                              [
                                t("Agent"),
                                grant.agent_id &&
                                  (byId.has(grant.agent_id)
                                    ? agentName(byId.get(grant.agent_id))
                                    : grant.agent_id),
                              ],
                            ]}
                          />
                          {!grant.agent_id && (
                            <>
                              <p className="text-fg2">
                                {t(
                                  "Approval lets one agent review future messages and file names from this sender in this place. The agent cannot send replies.",
                                )}
                              </p>
                              <Field label={t("Agent for these messages")}>
                                <Select
                                  value={selected}
                                  disabled={busy}
                                  onChange={(value) => setAgent((old) => ({ ...old, [grant.id]: value }))}
                                  options={[
                                    { value: "", label: t("Choose an agent") },
                                    ...team
                                      .filter((a) => a.state === "active")
                                      .map((a) => ({ value: a.id, label: agentName(a) })),
                                  ]}
                                />
                              </Field>
                            </>
                          )}
                          <div className="flex flex-wrap gap-2">
                            {!grant.agent_id && (
                              <Button
                                kind="primary"
                                disabled={busy || !selected}
                                onClick={() => choose(bot, grant, { action: "approve", agent_id: selected })}
                              >
                                {t("Approve Discord access")}
                              </Button>
                            )}
                            <Button
                              kind="ghost"
                              disabled={busy}
                              onClick={() => choose(bot, grant, { action: "revoke" })}
                            >
                              {grant.agent_id ? t("Revoke Discord access") : t("Decline Discord access")}
                            </Button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </Section>
              ))}
            </div>
          ) : (
            <p>{t("Connect a Discord bot in Connections to manage its access here.")}</p>
          )
        }
      </Load>
    </Dialog>
  );
}
