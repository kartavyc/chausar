import type { Receipt } from "@/contracts";
import { useOp, useOperations, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Empty,
  List,
  Load,
  Page,
  Row,
  Section,
  Segmented,
  StateLabel,
  Time,
  Waiting,
  ErrorNote,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan, useRole } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { PersonalRecap } from "./recap";
import { AgentRuns } from "./runs";
import { Timeline } from "./timeline";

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
      {view === "recap" && <PersonalRecap key={`personal-recap:${ws}`} />}
      {view === "outside" && <Outside />}
      {view === "all" && <Timeline key={`timeline:${ws}`} />}
      {!view && (!role || !operations ? <Waiting /> : <Empty title={t("Activity is unavailable here")} />)}
    </Page>
  );
}

function Outside() {
  const ws = useWorkspace().id;
  const receipts = useOp("receipts.list", {}, { topics: ["devices", "workspaces", "privacy"] });
  if (receipts.error) return <ErrorNote error={receipts.error} onRetry={() => void receipts.refetch()} />;
  const all = (receipts.data ?? []).filter((r) => r.workspace_id === ws);
  const unsure = all.filter((r) => r.state === "uncertain");
  const rest = all.filter((r) => r.state !== "uncertain");
  return (
    <Load
      query={receipts}
      isEmpty={() => !all.length}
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
            <Section title={t("Action history")}>
              <Receipts list={rest} />
            </Section>
          )}
        </>
      )}
    </Load>
  );
}
function Receipts({ list }: { list: Receipt[] }) {
  const can = useCan();
  const linked = useOperations().data?.has("receipts.get") && can("receipts.get") && canOpen("receipt");
  return (
    <List>
      {list.map((r) => (
        <Row
          key={r.id}
          stack
          title={<bdi className="whitespace-normal wrap-anywhere">{said(r.summary)}</bdi>}
          sub={said(r.error)}
          meta={
            <>
              <StateLabel state={r.state} />
              <Time at={r.updated_at} />
            </>
          }
          onOpen={linked ? () => openPanel("receipt", r.id) : undefined}
        />
      ))}
    </List>
  );
}
