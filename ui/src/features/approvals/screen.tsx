import { FileBatches } from "./batch";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, List, Load, Page, Row, Section, StateLabel, Status, Time } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { useWho } from "@/features/agents/use-agents";
import { WatchedApproval } from "./watching";
import { ownPermissionStanding } from "./own-permission";
import { useWaiting } from "./waiting";
import { heading } from "./who";

export default function Approvals() {
  const waiting = useWaiting();
  const all = useOp("approvals.list", {});
  const who = useWho();
  const answered = (all.data ?? [])
    .filter((a) => a.state !== "pending" && !waiting.list.some((w) => w.id === a.id))
    .slice(0, 30);
  return (
    <Page
      title={t("Needs you")}
      actions={
        <Button asChild>
          <Link to="/permissions">{t("Permissions")}</Link>
        </Button>
      }
    >
      <FileBatches list={waiting.query.error ? [] : (waiting.query.data ?? [])} />
      <Load
        query={waiting.query}
        isEmpty={() => waiting.list.length === 0}
        empty={
          <Empty title={t("Nothing is waiting for you")}>
            {t("Anything that needs your yes comes here.")}
          </Empty>
        }
      >
        {() => (
          <div className="flex flex-col gap-3">
            {waiting.list.map((a) => (
              <WatchedApproval key={a.id} approval={a} />
            ))}
          </div>
        )}
      </Load>
      {answered.length > 0 && (
        <Section title={t("Answered")} className="mt-10">
          <List>
            {answered.map((a) => {
              const decision = ownPermissionStanding(a);
              return (
                <Row
                  key={a.id}
                  title={heading(a)}
                  sub={who.actor(a.actor, { asking: true })}
                  meta={
                    <>
                      {decision ? (
                        <Status tone={decision[0]} icon={decision[2]}>
                          {t(decision[1])}
                        </Status>
                      ) : (
                        <StateLabel
                          state={a.state}
                          words={{
                            declined: ["quiet", "You said no"],
                            expired: ["quiet", "Not answered"],
                            withdrawn: ["quiet", "Not needed"],
                            approved: ["working", "Doing it"],
                          }}
                        />
                      )}
                      <Time at={a.updated_at} className="w-16 text-right" />
                    </>
                  }
                  onOpen={() => openPanel("approval", a.id)}
                />
              );
            })}
          </List>
        </Section>
      )}
    </Page>
  );
}
