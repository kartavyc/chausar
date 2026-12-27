/**
 * The people behind a figure on the numbers screen: everyone at a stage, everyone who reached a stage
 * and who of them went further, whom we wait on, or whose history came over incomplete. `id` says
 * which: `stage:<stage>`, `step:<n>`, `on:<candidate|us|third_party>`, `waiting:owner`, `history`.
 */
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { List, Load, Row, Section } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { STAGE, TOPICS } from "./words";

type Person = { id: string; name: string };

function People({ list }: { list: Person[] }) {
  if (!list.length) return <p className="py-1 text-fg2">{t("Nobody.")}</p>;
  return (
    <List>
      {list.map((p) => (
        <Row key={p.id} title={p.name} to={`/careers/people/${p.id}`} />
      ))}
    </List>
  );
}

export default function NumbersPanel({ id }: PanelProps) {
  const [kind, which = ""] = id.split(":") as [string, string?];
  const figures = useOp(
    "careers.figures",
    {},
    { topics: TOPICS, enabled: ["stage", "step", "history"].includes(kind) },
  );
  const people = useOp("careers.candidates", {}, { topics: TOPICS, enabled: kind === "on" });
  const waiting = useOp("careers.applications_waiting", {}, { topics: TOPICS, enabled: kind === "waiting" });
  if (kind === "on") {
    const title =
      which === "us"
        ? t("Waiting on us")
        : which === "candidate"
          ? t("Waiting on the person")
          : t("Waiting on an employer or someone else");
    return (
      <Panel title={title}>
        <Load query={people}>
          {(all) => <People list={all.filter((p) => p.waiting_on === which && p.stage !== "closed")} />}
        </Load>
      </Panel>
    );
  }
  if (kind === "waiting")
    return (
      <Panel title={t("Applications to send or hand over")}>
        <Load query={waiting}>
          {(all) => (
            <People
              list={all
                .filter((w) => w.waiting_for === "owner")
                .map((w) => ({ id: w.application.candidate_id, name: w.candidate_name }))}
            />
          )}
        </Load>
      </Panel>
    );
  return (
    <Load query={figures}>
      {(f) => {
        if (kind === "stage")
          return (
            <Panel title={t(STAGE[which as keyof typeof STAGE] ?? which)}>
              <People list={f.stages.find((s) => s.stage === which)?.people ?? []} />
            </Panel>
          );
        if (kind === "history")
          return (
            <Panel title={t("Left out of the steps")}>
              <p className="mb-3 text-fg2">
                {t(
                  "Their history came over from the old service without its beginning, so they are not counted in the steps.",
                )}
              </p>
              <People list={f.without_history} />
            </Panel>
          );
        const s = f.steps[Number(which)];
        if (!s) return <Panel title={t("Numbers")}>{t("Nobody.")}</Panel>;
        const on = new Set(s.went_on.map((p) => p.id));
        return (
          <Panel title={t("{on} of {all}", { on: s.went_on.length, all: s.reached.length })}>
            <Section title={t("Went further")}>
              <People list={s.went_on} />
            </Section>
            <Section title={t("Not yet further")}>
              <People list={s.reached.filter((p) => !on.has(p.id))} />
            </Section>
          </Panel>
        );
      }}
    </Load>
  );
}
