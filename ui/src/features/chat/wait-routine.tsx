/**
 * Choose a routine for this chat to wait for. The chat gets one card that follows it. Nothing is
 * started or changed: the routine runs when it would have and reports where it always does.
 */
import { useAction, useOp } from "@/engine";
import { TOPICS, states, whenOf } from "@/features/routines/words";
import { t } from "@/i18n";
import { Button, Dialog, Empty, List, Load, Row, StateLabel, Time, toast } from "@/kit";

export function WaitForRoutine({ chat, close }: { chat: string; close: () => void }) {
  const q = useOp("routines.list", {}, { topics: TOPICS });
  const wait = useAction("conversations.wait_for_routine", {
    onSuccess: (out) => {
      if (!out.added) toast(t("This chat is already waiting for that routine."));
      close();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Wait for a routine")}
      about={t("This chat shows how it goes. The routine runs and reports as it did before.")}
      actions={<Button onClick={close}>{t("Close")}</Button>}
    >
      <Load query={q}>
        {(all) => {
          // A finished one can still be on its last time.
          const rows = all.filter((r) => r.state !== "removed" && (r.state !== "finished" || r.run_id));
          if (!rows.length) return <Empty title={t("No routine to wait for")} />;
          return (
            <List>
              {rows.map((r) => (
                <Row
                  key={r.id}
                  title={r.title}
                  stack
                  sub={
                    <>
                      {whenOf(r)}
                      {r.next_at && r.state === "active" ? (
                        <>
                          {" "}
                          · {t("Next")} <Time at={r.next_at} />
                        </>
                      ) : null}
                    </>
                  }
                  meta={<StateLabel state={r.state} words={states} />}
                  onOpen={() => !wait.isPending && wait.mutate({ conversation_id: chat, routine_id: r.id })}
                />
              ))}
            </List>
          );
        }}
      </Load>
    </Dialog>
  );
}
