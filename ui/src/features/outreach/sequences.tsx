import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import type { SequenceState } from "@/contracts";
import { Empty, Load, Select, StateLabel, Table, Time, nice } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useQueryValue } from "@/shell/router";
import { Frame } from "./frame";
import { SEQUENCE, TOPICS, nameOf } from "./words";

/** Every sequence, those that wait for a decision first. */
export default function SequencesScreen() {
  const [state, setState] = useQueryValue("state");
  const q = useOp(
    "outreach.list",
    { state: (state as SequenceState | null) ?? undefined, limit: 500 },
    { topics: TOPICS, keep: true },
  );
  return (
    <Frame
      width="full"
      tools={
        <>
          <Select
            quiet
            label={t("Show")}
            value={state ?? "all"}
            onChange={(v) => setState(v === "all" ? null : v)}
            options={[
              { value: "all", label: t("All") },
              ...Object.entries(SEQUENCE).map(([value, [, label]]) => ({ value, label: t(label) })),
            ]}
          />
          {q.data && (
            <span className="ml-auto text-sm text-mute">
              {tn(q.data.total, "1 sequence", "{n} sequences")}
            </span>
          )}
        </>
      }
    >
      <Load
        query={q}
        isEmpty={(p) => p.sequences.length === 0}
        empty={
          <Empty title={state ? t("None like that") : t("No sequences yet")}>
            {state
              ? undefined
              : t(
                  "Ask an agent to write to someone, or start a playbook that does. What it prepares appears here.",
                )}
          </Empty>
        }
      >
        {(p) => (
          <Table
            label={t("Sequences")}
            rows={p.sequences}
            id={(s) => s.id}
            className="max-h-[calc(100dvh-10rem)]"
            onOpen={(s) => openPanel("sequence", s.id)}
            columns={[
              {
                id: "to",
                title: t("To"),
                cell: (s) => nameOf(s.recipient),
                sort: (s) => nameOf(s.recipient),
              },
              { id: "subject", title: t("For"), cell: (s) => s.subject ?? nice(s.purpose), hide: "medium" },
              {
                id: "state",
                title: t("State"),
                width: "11rem",
                cell: (s) => <StateLabel state={s.state} words={SEQUENCE} />,
                sort: (s) => s.state,
              },
              {
                id: "sent",
                title: t("Sent"),
                width: "6rem",
                align: "right",
                cell: (s) => t("{sent} of {all}", { sent: s.sent, all: s.steps }),
                sort: (s) => s.sent,
                hide: "narrow",
              },
              {
                id: "next",
                title: t("Next"),
                width: "10rem",
                cell: (s) => s.next_at && <Time at={s.next_at} />,
                sort: (s) => s.next_at,
                hide: "medium",
              },
            ]}
          />
        )}
      </Load>
    </Frame>
  );
}
