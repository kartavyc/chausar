import { useMemo } from "react";
import type { Event, Receipt } from "@/contracts";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Empty, List, Load, Page, Row, Section, Segmented, StateLabel, Time, dayLabel } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useQueryValue } from "@/shell/router";
import { by, sentence, worthShowing } from "./words";

export default function ActivityScreen() {
  // The chosen view lives in the address, so back, reload and new windows keep it.
  const [view, setView] = useQueryValue("view");
  return (
    <Page
      title={t("Activity")}
      tools={
        <Segmented
          label={t("Show")}
          value={view === "outside" ? "outside" : "all"}
          onChange={(v) => setView(v === "all" ? null : v)}
          options={[
            { value: "all", label: t("Everything") },
            { value: "outside", label: t("Sent or done outside") },
          ]}
        />
      }
    >
      {view === "outside" ? <Outside /> : <Everything />}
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
