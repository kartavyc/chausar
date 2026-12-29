import { MoreAction, type ComposerMore } from "../chat/composer-more";
import { Monitor } from "lucide-react";
import { useState } from "react";
import type { Agent, Choice, Conversation } from "@/contracts";
import { useCall, useHasAll, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import type { DraftStore } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { Dialog, IconButton, useStore } from "@/kit";
import { usePlace } from "@/shell/router";
import { Start, type Selection } from "./start";
import { useComputerSessions } from "./session";

const needed = ["computer.apps", "computer.tree", "computer.release"];
const hasTools = (agent: Agent) =>
  !agent.tools?.length ||
  needed.every((op) =>
    agent.tools?.some((pattern) =>
      pattern.endsWith("*") ? op.startsWith(pattern.slice(0, -1)) : op === pattern,
    ),
  );
const same = (a?: Choice | null, b?: Choice | null) =>
  (a?.provider_id ?? null) === (b?.provider_id ?? null) &&
  (a?.model ?? null) === (b?.model ?? null) &&
  (a?.effort ?? null) === (b?.effort ?? null);
const solo = (c: Conversation, a: Agent) =>
  c.workspace_id === a.workspace_id &&
  c.kind === "direct" &&
  c.state === "open" &&
  c.agent_ids.length === 1 &&
  c.agent_ids[0] === a.id &&
  !c.queued &&
  !c.active.length;

type Props = {
  more?: ComposerMore;
  draft: DraftStore;
  agent?: Agent;
  conversation?: Conversation;
  disabled: boolean;
  send: (selection: Selection, id: string) => Promise<void>;
};

/** A computer request belongs to this draft and this recipient. Never
 * substitute the default agent or keep a process id for another day. */
export function ChatComputer({ more, draft, agent, conversation, disabled, send }: Props) {
  const { path, query } = usePlace();
  const call = useCall();
  const ws = useWorkspace();
  const role = useComputerSessions().data?.view_role;
  const [open, show] = useState(false);
  const data = useStore(draft);
  const supported = useHasAll([
    "agents.get",
    "conversations.get",
    "computer.status",
    "computer.start_task",
    "computer.sessions",
    "computer.apps",
    "computer.allow_app",
    "computer.stop",
    "computer.tree",
    "computer.release",
  ]);
  if (
    !supported ||
    (role && role !== "host") ||
    query.get("compact") === "1" ||
    (conversation ? path !== "/chat/" + conversation.id : path !== "/chat/new" && path !== "/chat")
  )
    return null;
  const blocker =
    !agent ||
    agent.workspace_id !== ws.id ||
    agent.hidden ||
    agent.state !== "active" ||
    (conversation && conversation.kind !== "direct")
      ? t("Choose one active agent in a direct chat to use computer controls.")
      : conversation && !solo(conversation, agent)
        ? t("Wait for the work in this chat to finish before starting a computer task.")
        : !hasTools(agent)
          ? t("This agent doesn’t have the tools to use apps. Review its tools in Agents.")
          : data.files.length || data.skill || data.tool || data.tab || data.replyTo !== undefined
            ? t(
                "Use a plain text draft. Set aside the attached items or reply before starting a computer task.",
              )
            : null;
  const textIssue =
    data.mentions?.length || /(^|[^\p{L}\p{N}])@/u.test(data.text) || data.text.trimStart().startsWith("/")
      ? t("Remove mentions and slash commands so the task goes only to the selected agent.")
      : null;
  const check = async (a: Agent) => {
    const [current, chat, sessions] = await Promise.all([
      call("agents.get", { id: a.id }),
      conversation && call("conversations.get", { id: conversation.id }),
      call("computer.sessions", {}),
    ]);
    return (
      draft.get() === data &&
      !sessions.active.length &&
      current.id === a.id &&
      current.workspace_id === ws.id &&
      current.name === a.name &&
      current.updated_at === a.updated_at &&
      current.state === "active" &&
      !current.hidden &&
      hasTools(current) &&
      same(current, a) &&
      (!conversation ||
        (!!chat &&
          chat.id === conversation.id &&
          solo(chat, a) &&
          same(chat.choice, conversation.choice) &&
          chat.last_at === conversation.last_at))
    );
  };
  const close = () => show(false);
  return (
    <>
      <MoreAction
        more={more}
        slot="computer"
        label={t("Use computer")}
        icon={Monitor}
        hint={t("Choose which apps the agent can use")}
        disabled={disabled}
        onSelect={() => show(true)}
      >
        <IconButton
          label={t("Use computer")}
          icon={Monitor}
          aria-haspopup="dialog"
          disabled={disabled}
          onClick={() => show(true)}
        />
      </MoreAction>
      {open &&
        (blocker || !agent ? (
          <Dialog open onOpenChange={show} title={t("Use computer")}>
            <p role="status">{blocker}</p>
          </Dialog>
        ) : (
          <Start
            onClose={close}
            chat={{
              draft,
              issue: textIssue,
              recipient: agentName(agent),
              check: () => check(agent),
              send: (selection) => send(selection, agent.id),
            }}
          />
        ))}
    </>
  );
}
