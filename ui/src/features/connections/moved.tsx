import { useState } from "react";
import { useAction, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { useMay } from "@/shell/role";
import { Note } from "./belongs";

type Named = { id: string; title: string };
/** What `connections.moved_waiting` and a refused send carry (typed here until contracts.ts has it). */
export type MovedRecord = {
  record_id: string;
  record_title: string;
  field: string;
  from: Named[];
  to: Named[];
  by: string;
};
export type WaitingRecord = MovedRecord & {
  client_id: string;
  connection_id: string;
  tried_by: string;
  at: number;
};

/** Who moved it, in the person's language. The engine says `an agent`, `a workflow` or `the system`. */
function by(who: string): string {
  if (who === "an agent") return t("an agent");
  if (who === "a workflow") return t("a workflow");
  return t("the system");
}
const names = (l: Named[]) => (l.length ? l.map((n) => n.title).join(", ") : t("nobody"));

/** Records an agent or workflow moved to another client, for which a message was refused. */
export function useMovedWaiting() {
  const may = useMay("connections.moved_waiting");
  const q = useOp("connections.moved_waiting", {}, { topics: ["connections", "objects"], enabled: may });
  return { list: (q.data ?? []) as unknown as WaitingRecord[], query: q };
}

/**
 * One moved record, with the two things the owner can do: say it belongs to the client it holds now,
 * or put it back. Anyone else reads who can.
 */
export function Moved({ w }: { w: WaitingRecord }) {
  const call = useCall();
  const confirm = useAction("connections.confirm_record");
  const mayConfirm = useMay("connections.confirm_record");
  const mayPut = useMay("objects.update");
  const [putting, setPutting] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const to = w.to.length === 1 ? w.to[0] : undefined;
  const back = w.from.length ? w.from : undefined;
  const putBack = async () => {
    if (!back) return;
    setPutting(true);
    setFailed(null);
    try {
      const ids = back.map((n) => n.id);
      const o = await call("objects.get", { id: w.record_id });
      await call("objects.update", {
        id: w.record_id,
        version: o.version,
        fields: { [w.field]: ids.length === 1 ? ids[0] : ids },
      });
    } catch (e) {
      setFailed(e instanceof Error ? e.message : t("Something went wrong."));
    } finally {
      setPutting(false);
    }
  };
  return (
    <div className="flex flex-col gap-2">
      <Note tone="needs">
        {t("{record} was moved from {from} to {to} by {who}, not by a person. Nothing was sent for it.", {
          record: w.record_title,
          from: names(w.from),
          to: names(w.to),
          who: by(w.by),
        })}
      </Note>
      {mayConfirm || mayPut ? (
        <div className="flex flex-wrap gap-2">
          {to && mayConfirm && (
            <Button
              kind="primary"
              busy={confirm.isPending}
              onClick={() => confirm.mutate({ record_id: w.record_id, client_id: to.id })}
            >
              {t("Yes, this belongs to {name}", { name: to.title })}
            </Button>
          )}
          {back && mayPut && (
            <Button busy={putting} onClick={() => void putBack()}>
              {t("Put it back to {name}", { name: names(back) })}
            </Button>
          )}
        </div>
      ) : (
        <p className="text-sm text-mute">{t("Ask the owner to say whose it is.")}</p>
      )}
      {failed && <p className="text-sm text-fail">{failed}</p>}
    </div>
  );
}

/** The ones waiting, optionally only those refused on one account. */
export function MovedList({ connectionId, className }: { connectionId?: string | null; className?: string }) {
  const { list } = useMovedWaiting();
  const mine = list.filter((w) => !connectionId || w.connection_id === connectionId);
  if (!mine.length) return null;
  return (
    <section
      aria-label={t("Whose record is it?")}
      className={cx("flex flex-col gap-4 rounded-lg border border-line p-4", className)}
    >
      {mine.map((w) => (
        <Moved key={w.record_id + w.client_id} w={w} />
      ))}
    </section>
  );
}
