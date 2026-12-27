/** A plan being switched on, part by part, or why it could not be. */
import type { Plan } from "@/contracts";
import { t } from "@/i18n";
import { List, Row, Section, StateIcon } from "@/kit";
import { partKinds } from "./switch-on";

export function Switching({ plan }: { plan: Plan }) {
  const s = plan.switching;
  if (!s || s.state === "done") return null;
  if (s.state === "undone")
    return plan.state === "ready" || plan.new_parts > 0 ? (
      <div role="status" className="mb-8 rounded-md bg-inner px-3 py-2.5">
        <p className="font-medium">{t("It was not switched on")}</p>
        {s.problem && <p className="mt-1">{s.problem}</p>}
        <p className="mt-1 text-fg2">
          {s.still_there.length > 0
            ? t("These are still there and are yours to keep or remove: {names}", {
                names: s.still_there.join(", "),
              })
            : t("Everything that was made was taken away again. The plan is as it was.")}
        </p>
      </div>
    ) : null;
  const back = s.state === "undoing";
  return (
    <Section title={back ? t("Taking it back") : t("Switching on")} className="mb-8">
      {s.problem && <p className="mb-2">{s.problem}</p>}
      <div role="status">
        <List>
          {s.steps.map((x, i) => (
            <Row
              key={i}
              lead={<StateIcon tone={x.id && !back ? "done" : x.id ? "working" : "quiet"} />}
              title={<span className="font-normal">{x.title}</span>}
              meta={t(partKinds[x.kind])}
            />
          ))}
        </List>
      </div>
    </Section>
  );
}
