import { useState } from "react";
import type { Conversation } from "@/contracts";
import { useOp } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { EditRoutine } from "@/features/routines/edit";
import { states, TOPICS, whenOf } from "@/features/routines/words";
import { t } from "@/i18n";
import { Button, Dialog, Empty, List, Load, Row, StateLabel, Time } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";

/** The routine panel owns changes, including the extra review for routines written by an agent. */
export function FollowUps({ c, close }: { c: Conversation; close: () => void }) {
  const q = useOp("routines.list", {}, { topics: TOPICS });
  const can = useCan();
  const { byId, lead } = useAgents();
  const asleep = useAsleep();
  const [making, setMaking] = useState(false);
  const create = can("routines.save") && can("messages.send") && c.state === "open" && !asleep;
  const open = (id: string) => {
    close();
    openPanel("routine", id);
  };
  if (making && create)
    return (
      <EditRoutine
        followUp={{ conversation_id: c.id, agent_id: c.agent_ids[0], prompt: "" }}
        onSaved={open}
        onClose={() => setMaking(false)}
      />
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Follow-ups in this chat")}
      about={t("Open a follow-up to change the schedule, pause it or see past replies.")}
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          {create && (
            <Button kind="primary" onClick={() => setMaking(true)}>
              {t("New follow-up")}
            </Button>
          )}
        </>
      }
    >
      <Load query={q}>
        {(all) => {
          const rows = all.filter((r) => "prompt" in r.do && r.do.conversation_id === c.id);
          if (!rows.length) return <Empty title={t("No follow-ups in this chat yet")} />;
          return (
            <List>
              {rows.map((r) => {
                const id = "prompt" in r.do ? r.do.agent_id : null;
                const who = id ? byId.get(id) : lead;
                return (
                  <Row
                    key={r.id}
                    title={r.title}
                    stack
                    sub={
                      <>
                        {who ? agentName(who) : t("Agent unavailable")} · {whenOf(r)}
                        {r.next_at && r.state === "active" ? (
                          <>
                            {" "}
                            · {t("Next")} <Time at={r.next_at} />
                          </>
                        ) : null}
                      </>
                    }
                    meta={<StateLabel state={r.state} words={states} />}
                    onOpen={() => open(r.id)}
                  />
                );
              })}
            </List>
          );
        }}
      </Load>
    </Dialog>
  );
}
