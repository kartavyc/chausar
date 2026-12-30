import { FileBatches } from "./batch";
import { useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, List, Load, Page, Row, Section, Status, Time } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { useWho } from "@/features/agents/use-agents";
import { WatchedApproval } from "./watching";
import { standing } from "./summary";
import { useWaiting } from "./waiting";
import { heading } from "./who";

export default function Approvals() {
  const workspace = useWorkspace().id;
  const all = useOp("approvals.list", {});
  const waiting = useWaiting(all.error ? undefined : all.data);
  const who = useWho();
  const first = waiting.list.find((item) => item.state === "pending");
  const answered = (all.error ? [] : (all.data ?? []))
    .filter(
      (a) =>
        a.workspace_id === workspace && a.state !== "pending" && !waiting.list.some((w) => w.id === a.id),
    )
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
      <FileBatches list={waiting.query.error ? [] : waiting.pending} />
      <Load
        query={waiting.query}
        isEmpty={() => waiting.list.length === 0}
        empty={
          <Empty title={t("Nothing is waiting for you")} className={answered.length ? "py-5!" : undefined} />
        }
      >
        {() => (
          <div className="flex min-w-0 flex-col gap-4">
            {waiting.count > 0 && (
              <p className="text-sm font-medium text-fg2">
                {tn(waiting.count, "1 request waiting", "{n} requests waiting")}
              </p>
            )}
            {waiting.list.map((a) => (
              <WatchedApproval key={a.id} approval={a} primary={a.id === first?.id} />
            ))}
          </div>
        )}
      </Load>
      {answered.length > 0 && (
        <Section title={t("Request history")} className="mt-10">
          <List>
            {answered.map((a) => {
              const [tone, words, icon] = standing(a, undefined);
              return (
                <Row
                  key={a.id}
                  stack
                  title={heading(a)}
                  sub={who.actor(a.actor, { asking: true })}
                  meta={
                    <>
                      <Status tone={tone} icon={icon} className="max-w-60 whitespace-normal! wrap-anywhere">
                        {t(words)}
                      </Status>
                      <Time at={a.updated_at} className="text-right" />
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
