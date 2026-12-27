/** Every plan, the running one first, and the ways to the rest of what the advice rests on. */
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, List, Load, Page, Row, StateLabel, Status, when } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";

import { ContinuePlan, usePlanStep } from "@/features/home/continue-plan";
import { ReadyPlan } from "./ready-plan";
import { StartPlan } from "./start-plan";
import { planWords } from "./words";

export default function Plans() {
  const resume = usePlanStep();
  const plans = useOp("plans.list", {});
  const ways = useOp("options.list", {}, { topics: ["plans"] });
  const talks = useHas("conversations.create");
  const may = useMay("conversations.create") && talks;
  return (
    <Page
      title={t("Plans")}
      actions={
        <>
          {Boolean(ways.data?.length) && (
            <Button size="sm" onClick={() => openPanel("ways", "all")}>
              {t("Ways to earn")}
            </Button>
          )}
          <Button size="sm" onClick={() => openPanel("about", "me")}>
            {t("What we know about you")}
          </Button>
        </>
      }
    >
      {resume?.ready ? (
        <ReadyPlan plan={resume.ready} step={resume} />
      ) : (
        resume && <ContinuePlan step={resume} />
      )}
      <Load query={plans} empty={may ? <StartPlan /> : <Empty title={t("No plan yet")} />}>
        {(all) => (
          <List>
            {all
              .filter((p) => p.id !== resume?.ready?.id)
              .map((p) => (
                <Row
                  key={p.id}
                  title={p.title}
                  sub={
                    p.waiting ? (
                      <Status tone="needs">{t("A change waits for you")}</Status>
                    ) : (
                      <StateLabel state={p.state} words={planWords} />
                    )
                  }
                  meta={when(p.updated_at)}
                  to={`/plans/${p.id}`}
                />
              ))}
          </List>
        )}
      </Load>
    </Page>
  );
}
