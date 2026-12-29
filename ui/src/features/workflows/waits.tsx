import { useOp } from "@/engine";
import { t } from "@/i18n";
import { List, Row, Section, StateLabel, Time } from "@/kit";
import { QuestionCard } from "./question";
import { inTheWay, needsYou, runWords } from "./words";

/** Runs that cannot go on without the person, and the questions they asked. */
export function Waits() {
  const topics = ["workflow_runs", "workflow_steps"];
  const questions = useOp("workflows.questions", {}, { topics });
  const runs = useOp("workflows.runs", { states: ["waiting"], limit: 50 }, { topics });
  // Keep separate limits so old failures cannot crowd out active requests.
  const failed = useOp("workflows.runs", { states: ["failed"], limit: 50 }, { topics });
  const asked = new Set(questions.data?.map((q) => q.run_id));
  const rest = (runs.data?.runs ?? []).filter((r) => !asked.has(r.id) && r.waits.some(needsYou));
  const checks = (failed.data?.runs ?? []).filter((r) => r.waits.some((w) => w.kind === "receipt"));
  if (!questions.data?.length && !rest.length && !checks.length) return null;
  return (
    <Section title={t("Waiting for you")}>
      <div className="flex flex-col gap-3">
        {questions.data?.map((q) => (
          <QuestionCard key={q.id} question={q} titled />
        ))}
        {(rest.length > 0 || checks.length > 0) && (
          <List aria-label={t("Waiting for you")}>
            {[...checks, ...rest].map((r) => (
              <Row
                key={r.id}
                to={`/workflows/runs/${r.id}`}
                title={r.title}
                sub={
                  r.state === "failed"
                    ? t("Check this action before continuing the run.")
                    : inTheWay(r.waits.find(needsYou))
                }
                meta={
                  <>
                    <Time at={r.created_at} />
                    <StateLabel state="needs_you" words={runWords} />
                  </>
                }
                stack
              />
            ))}
          </List>
        )}
      </div>
    </Section>
  );
}

/** The questions workflows are waiting on, answerable where they are shown. For Home. */
export function OpenQuestions() {
  const questions = useOp("workflows.questions", {}, { topics: ["workflow_runs", "workflow_steps"] });
  if (!questions.data?.length) return null;
  return (
    <section aria-label={t("Questions from workflows")} className="mb-10 flex flex-col gap-3 last:mb-0">
      {questions.data.map((q) => (
        <QuestionCard key={q.id} question={q} titled />
      ))}
    </section>
  );
}
