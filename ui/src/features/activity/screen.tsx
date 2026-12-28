import { useMemo } from "react";
import type { Event, Receipt } from "@/contracts";
import { useOp, useOperations, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Empty, List, Load, Page, Row, Section, Segmented, StateLabel, Time, Waiting, dayLabel } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useRole } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { PersonalRecap } from "./recap";
import { AgentRuns } from "./runs";
import { by, sentence, worthShowing } from "./words";

export default function ActivityScreen() {
  // The chosen view lives in the address, so back, reload and new windows keep it.
  const [requested, setView] = useQueryValue("view");
  const ws = useWorkspace().id;
  const { data: operations } = useOperations();
  const can = useCan();
  const role = useRole();
  const options = [
    { value: "all", label: t("Everything"), op: "activity.list" },
    { value: "runs", label: t("Agent runs"), op: "runs.list" },
    { value: "recap", label: t("Personal recap"), op: "conversations.recap" },
    { value: "outside", label: t("Sent or done outside"), op: "receipts.list" },
  ].filter(({ op }) => operations?.has(op) && can(op));
  const view = options.find(({ value }) => value === requested)?.value ?? options[0]?.value;
  return (
    <Page
      title={t("Activity")}
      tools={
        view && options.length > 1 ? (
          <Segmented
            label={t("Show")}
            value={view}
            onChange={(v) => setView(v === "all" ? null : v)}
            options={options}
          />
        ) : undefined
      }
    >
      {view === "runs" && <AgentRuns key={ws} />}
      {view === "recap" && <PersonalRecap key={ws} />}
      {view === "outside" && <Outside />}
      {view === "all" && <Everything />}
      {!view && (!role || !operations ? <Waiting /> : <Empty title={t("Activity is unavailable here")} />)}
    </Page>
  );
}

function Everything() {
  // No polling and no refetch button: the engine's events keep this current.
  // Jobs, counting and setting itself up are how the engine works, not something anyone did.
  const events = useOp("activity.list", { limit: 200 }, { select: worthOnly });
  return (
    <Load query={events} empty={<Empty title={t("Nothing has happened here yet")} />}>
      {(list) =>
        byDay(list).map(([day, items]) => (
          <Section key={day} title={day}>
            <List>
              {items.map((e) => {
                const { text, about } = sentence(e);
                return (
                  <Row
                    key={e.seq}
                    title={text}
                    sub={about}
                    meta={
                      <>
                        <span>{by(e.actor)}</span>
                        <Time at={e.at} clock className="w-16 text-right" />
                      </>
                    }
                  />
                );
              })}
            </List>
          </Section>
        ))
      }
    </Load>
  );
}
const worthOnly = (list: Event[]) => list.filter(worthShowing);
function byDay(list: Event[]): [string, Event[]][] {
  return [...Map.groupBy(list, (e) => dayLabel(e.at))];
}

function Outside() {
  const receipts = useOp("receipts.list", {});
  // Work out what to show once per answer, not on every render.
  const { unsure, rest } = useMemo(() => {
    const all = receipts.data ?? [];
    return {
      unsure: all.filter((r) => r.state === "uncertain"),
      rest: all.filter((r) => r.state !== "uncertain"),
    };
  }, [receipts.data]);
  return (
    <Load
      query={receipts}
      empty={
        <Empty title={t("Nothing has left Chausar")}>
          {t("Messages, posts and payments will be listed here with proof of each one.")}
        </Empty>
      }
    >
      {() => (
        <>
          {unsure.length > 0 && (
            <Section title={tn(unsure.length, "1 to check", "{n} to check")}>
              <Receipts list={unsure} />
            </Section>
          )}
          {rest.length > 0 && (
            <Section title={t("Done and recorded")}>
              <Receipts list={rest} />
            </Section>
          )}
        </>
      )}
    </Load>
  );
}
const Receipts = ({ list }: { list: Receipt[] }) => (
  <List>
    {list.map((r) => (
      <Row
        key={r.id}
        title={said(r.summary)}
        sub={said(r.error)}
        meta={
          <>
            <StateLabel state={r.state} />
            <Time at={r.updated_at} />
          </>
        }
        onOpen={() => openPanel("receipt", r.id)}
      />
    ))}
  </List>
);
