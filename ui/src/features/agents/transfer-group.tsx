import { Download } from "lucide-react";
import { useEffect, useState } from "react";
import type { Agent, Conversation } from "@/contracts";
import { useCall, useHas, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Field, Select } from "@/kit";
import { maxGroupAgents } from "./bot-exchange";
import { agentName } from "./names";

/** Pick the agents for one ZIP. A group chat only ticks its members; nothing is chosen for the owner. */
export function GroupPicker({
  team,
  ticked,
  change,
  busy,
  review,
}: {
  team: Agent[];
  ticked: string[];
  change: (ids: string[]) => void;
  busy: boolean;
  review: (ids: string[]) => void;
}) {
  const call = useCall();
  const ws = useWorkspace();
  const canReadChats = useHas("conversations.list");
  const [chats, setChats] = useState<Conversation[]>([]);
  const [problem, fail] = useState("");
  const [left, setLeft] = useState(0);
  useEffect(() => {
    if (!canReadChats) return;
    let live = true;
    void (async () => {
      try {
        const rows = await call("conversations.list", { limit: 1000 });
        if (live)
          setChats(
            rows.filter((c) => c.workspace_id === ws.id && c.kind === "group" && c.state !== "archived"),
          );
      } catch {
        if (live) fail(t("Group chats could not be loaded. Choose agents from the list."));
      }
    })();
    return () => {
      live = false;
    };
  }, [call, canReadChats, ws.id]);
  // An agent that has since been removed or hidden drops out of the choice.
  const chosen = team.filter((a) => ticked.includes(a.id)).map((a) => a.id);
  return (
    <div className="flex w-full flex-col items-start gap-3">
      <p className="text-sm text-mute">
        {t("Each agent gets its own file in one Rakazo ZIP. The files do not record groups.")}
      </p>
      {problem && (
        <p role="alert" className="text-sm text-fail">
          {problem}
        </p>
      )}
      {chats.length > 0 && (
        <div className="w-full">
          <Field label={t("Tick the agents in a group chat")}>
            <Select
              disabled={busy}
              value=""
              placeholder={t("Choose a group chat")}
              options={chats.map((c) => ({ value: c.id, label: c.title.trim() || t("Group chat") }))}
              onChange={(id) => {
                const members = chats.find((c) => c.id === id)?.agent_ids ?? [];
                const here = members.filter((member) => team.some((a) => a.id === member));
                setLeft(members.length - here.length);
                change([...new Set([...chosen, ...here])]);
              }}
            />
          </Field>
        </div>
      )}
      {left > 0 && (
        <p role="status" className="text-sm text-fg2">
          {tn(
            left,
            "One member of that chat is not in your agent list.",
            "{n} members of that chat are not in your agent list.",
          )}
        </p>
      )}
      <ul className="flex max-h-56 w-full flex-col gap-2 overflow-auto">
        {team.map((a) => (
          <li key={a.id} className="wrap-anywhere">
            <Checkbox
              label={agentName(a)}
              disabled={busy}
              checked={chosen.includes(a.id)}
              onChange={(on) => change(on ? [...chosen, a.id] : chosen.filter((id) => id !== a.id))}
            />
          </li>
        ))}
      </ul>
      {chosen.length > maxGroupAgents && <p className="text-sm text-fail">{t("Choose up to 100 agents.")}</p>}
      <Button
        icon={Download}
        busy={busy}
        disabled={!chosen.length || chosen.length > maxGroupAgents}
        onClick={() => review(chosen)}
      >
        {t("Review group setup")}
      </Button>
    </div>
  );
}
