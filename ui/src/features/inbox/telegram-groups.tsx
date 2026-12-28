import { Users } from "lucide-react";
import { useRef, useState } from "react";
import type { Ops } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, Facts, IconButton, Load, Tag } from "@/kit";
import { useOwner } from "@/shell/role";

type Membership = Ops["inbox.telegram_groups"]["output"][number];
type Decision = Ops["inbox.telegram_group_decide"]["input"];
type Action = Decision["action"] | "include" | "exclude";
type AccountLabel = (id: string) => string | undefined;

export function TelegramGroupsEntry({ account, narrow }: { account: AccountLabel; narrow: boolean }) {
  const [open, setOpen] = useState(false);
  const owner = useOwner();
  const workspace = useWorkspace().id;
  const available = useHasAll(["inbox.telegram_groups", "inbox.telegram_group_decide"]);
  if (!owner || !available) return null;
  return (
    <>
      {narrow ? (
        <IconButton icon={Users} label={t("Telegram groups")} onClick={() => setOpen(true)} />
      ) : (
        <Button onClick={() => setOpen(true)}>{t("Telegram groups")}</Button>
      )}
      {open && <TelegramGroups key={workspace} account={account} close={() => setOpen(false)} />}
    </>
  );
}

function membershipStatus(state: Membership["state"]) {
  switch (state) {
    case "pending":
      return t("Awaiting group approval");
    case "approved":
      return t("Group access approved");
    case "declined":
      return t("Group access declined");
    case "left":
      return t("Left the group");
  }
}

function historyStatus(enabled: boolean) {
  return enabled ? t("Recent messages included") : t("Current message only");
}

function decisionCopy(action: Action) {
  switch (action) {
    case "include":
      return {
        title: t("Include recent messages"),
        about: t(
          "Starting now, this agent can review up to 10 earlier texts this member sent to this bot in the same group and topic in the last 15 minutes. Each quote is limited to 320 characters. Other members’ agents get no history.",
        ),
      };
    case "exclude":
      return {
        title: t("Stop including recent messages"),
        about: t(
          "New and waiting reviews will use only the current message. This keeps the member’s group access and any reviews already started.",
        ),
      };
    case "approve":
      return {
        title: t("Approve group access"),
        about: t(
          "Approval applies only to future messages from approved members that address the bot. Each approved member’s own agent can receive those messages.",
        ),
      };
    case "decline":
      return {
        title: t("Decline group access"),
        about: t("Declining blocks group access for this member and their agent."),
      };
    case "leave":
      return {
        title: t("Leave for this member"),
        about: t("Leaving removes group access for this member and their agent."),
      };
  }
}

function identity(name: string | undefined, id: string) {
  const label = cleanName(name);
  return label ? `${label} · ${id}` : id;
}

function TelegramGroups({ account, close }: { account: AccountLabel; close: () => void }) {
  const groups = useOp(
    "inbox.telegram_groups",
    {},
    { topics: ["inbox_threads", "inbox_telegram_groups", "connections", "agents", "devices"] },
  );
  const { byId } = useAgents();
  const call = useCall();
  const canSetHistory = useHasAll(["inbox.telegram_group_history"]);
  const [review, setReview] = useState<{ member: Membership; action: Action }>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const [saved, setSaved] = useState<string>();
  const listFocus = useRef<HTMLDivElement>(null);

  const facts = (member: Membership) => (
    <Facts
      className="text-sm"
      rows={[
        [t("Telegram member"), identity(member.member_name, member.member_id)],
        [t("Telegram group"), identity(member.group_name, member.group_id)],
        [t("Telegram bot"), identity(account(member.connection_id), member.connection_id)],
        [
          t("Agent"),
          identity(
            byId.has(member.agent_id) ? agentName(byId.get(member.agent_id)) : undefined,
            member.agent_id,
          ),
        ],
      ]}
    />
  );
  const choose = (member: Membership, action: Action) => {
    setSaved(undefined);
    setError(undefined);
    setReview({ member, action });
  };
  const decide = async () => {
    if (!review || saving) return;
    const { member, action } = review;
    setSaving(true);
    try {
      const reviewed = { id: member.id, revision: member.revision };
      if (action === "include" || action === "exclude") {
        const result = await call("inbox.telegram_group_history", {
          ...reviewed,
          enabled: action === "include",
        });
        setSaved(historyStatus(result.history));
      } else {
        const result = await call("inbox.telegram_group_decide", { ...reviewed, action });
        setSaved(membershipStatus(result.state));
      }
    } catch (e) {
      setError(asError(e));
    } finally {
      await groups.refetch();
      setReview(undefined);
      setSaving(false);
    }
  };
  const copy = review && decisionCopy(review.action);
  return (
    <>
      <Dialog
        open
        title={t("Telegram groups")}
        about={t("Review group access for each paired Telegram member and their agent.")}
        onOpenChange={(open) => !open && !saving && close()}
        width="lg"
      >
        <div ref={listFocus} tabIndex={-1}>
          {error && (
            <ErrorNote
              className="mb-3"
              error={
                ["conflict", "not_found"].includes(error.code)
                  ? {
                      message: t("This group request changed. Review the latest membership before deciding."),
                    }
                  : error
              }
            />
          )}
          {!review && saved && (
            <p role="status" className="sr-only">
              {saved}
            </p>
          )}
          {groups.isError ? (
            <ErrorNote error={groups.error} onRetry={() => void groups.refetch()} />
          ) : (
            <Load
              query={groups}
              empty={
                <Empty title={t("No Telegram group requests")}>
                  {t("A request appears when a paired member posts in a group with the bot.")}
                </Empty>
              }
            >
              {(members) => (
                <ul className="divide-y divide-line">
                  {members.map((member) => (
                    <li key={member.id} className="flex flex-col items-start gap-3 py-3">
                      <Tag>{membershipStatus(member.state)}</Tag>
                      {facts(member)}
                      {member.state === "pending" && (
                        <div className="flex flex-wrap gap-2">
                          <Button size="sm" onClick={() => choose(member, "approve")}>
                            {t("Approve")}
                          </Button>
                          <Button size="sm" onClick={() => choose(member, "decline")}>
                            {t("Decline")}
                          </Button>
                        </div>
                      )}
                      {member.state === "approved" && (
                        <>
                          {canSetHistory && (
                            <span className="text-sm text-fg2">{historyStatus(member.history)}</span>
                          )}
                          <div className="flex flex-wrap gap-2">
                            {canSetHistory && (
                              <Button
                                size="sm"
                                onClick={() => choose(member, member.history ? "exclude" : "include")}
                              >
                                {decisionCopy(member.history ? "exclude" : "include").title}
                              </Button>
                            )}
                            <Button size="sm" onClick={() => choose(member, "leave")}>
                              {t("Leave for this member")}
                            </Button>
                          </div>
                        </>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </Load>
          )}
        </div>
      </Dialog>
      {review && copy && (
        <Dialog
          open
          title={copy.title}
          about={copy.about}
          returnTo={listFocus}
          onOpenChange={(open) => !open && !saving && setReview(undefined)}
          actions={
            <>
              <Button disabled={saving} onClick={() => setReview(undefined)}>
                {t("Cancel")}
              </Button>
              <Button
                kind={review.action === "approve" || review.action === "include" ? "primary" : "danger"}
                busy={saving}
                onClick={() => void decide()}
              >
                {copy.title}
              </Button>
            </>
          }
        >
          {facts(review.member)}
        </Dialog>
      )}
    </>
  );
}
