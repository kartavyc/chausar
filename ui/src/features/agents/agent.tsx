import { AgentRecords } from "../records/agent-records";
import { useTableAccess } from "../records/table-access";
import { AgentFiles } from "@/features/files/agent-files";
import { agentRoot, useAgentOwner } from "@/features/files/agent-scope";
import { ProfileField } from "./profile-field";
import { ProfileRequest } from "./profile-request";
import { MoreHorizontal, Settings2 } from "lucide-react";
import { useRef } from "react";
import { useAgentActions } from "./actions";
import { type Agent, type AgentUpdate, useAction, useHas, useWorkspace, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  Facts,
  IconButton,
  List,
  Load,
  Menu,
  Page,
  Row,
  Section,
  Segmented,
  StateLabel,
  Switch,
  Time,
  Waiting,
  confirm,
  duration,
  toast,
} from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { openPanel } from "@/shell/panel";
import { go, useQueryValue } from "@/shell/router";
import { works } from "@/features/ai/ask";
import { ModelPick } from "@/features/ai/model-pick";
import { useProviders } from "@/features/ai/use-providers";
import { useOwner } from "@/shell/role";
import { CheckIns } from "./check-ins";
import { memberNoticeAgent, useMemberNoticeAccess } from "./member-notice-access";
import { Details } from "./details";
import { SharedGuidance } from "./guidance";
import { Knows } from "./memory";
import { reviewedAccess } from "./tool-access";
import { Powers } from "./powers";
import { SharedAi } from "./required-ai";
import { AgentNotifications } from "./notification-level";
import { OpeningPlanSwitch } from "./opening-plans";
import { AgentPreferences } from "./preferences";
import { Face } from "./use-agents";
import { FirstTaskLink } from "./first-task";
import { agentName } from "./names";
import { useCan } from "@/shell/role";

type Tab =
  "about" | "preferences" | "notifications" | "may" | "work" | "knows" | "details" | "files" | "tables";
export default function AgentScreen({ params }: ScreenProps) {
  const id = params.id ?? "";
  const workspace = useWorkspace().id;
  const q = useOp("agents.get", { id }, { topics: ["runs", "devices", "workspaces"] });
  const [tab, setTab] = useQueryValue("tab");
  const owner = useOwner();
  const tables = useTableAccess(id);
  const personalNotices = useMemberNoticeAccess()(id);
  const now = (
    (tab === "preferences" || tab === "notifications") && owner !== true ? "about" : (tab ?? "about")
  ) as Tab;
  const up = { to: "/agents", label: t("Agents") };
  const a = !q.error && q.data?.id === id && q.data.workspace_id === workspace ? q.data : undefined;
  const dir = agentRoot(a, id, workspace);
  const hasFiles = useHas("files.list");
  const browse = useAgentOwner() && hasFiles && !q.error && dir;
  const controls = useAgentActions(true);
  const ref = useRef<HTMLButtonElement>(null);
  if (!a)
    return (
      <Page title={t("Agent")} up={up}>
        {controls.panels}
        {q.error ? (
          <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
        ) : q.data ? (
          <Empty title={t("Agent settings are unavailable here.")} />
        ) : (
          <Waiting />
        )}
      </Page>
    );
  const items = controls.actions(a, () => ref);
  return (
    <Page
      title={agentName(a)}
      up={up}
      lead={<Face agent={a} size={24} />}
      actions={
        <>
          {a.state !== "active" && <StateLabel state={a.state} />}
          {personalNotices && memberNoticeAgent(a) && (
            <Button icon={Settings2} onClick={() => openPanel("agent-settings", a.id)}>
              {t("Agent settings")}
            </Button>
          )}
          {!a.hidden && controls.allowChat(a.id) && a.state !== "archived" && (
            <>
              <FirstTaskLink agent={a} />
              <Button kind="primary" onClick={() => go(`/chat/new?with=${a.id}`)}>
                {t("Message")}
              </Button>
            </>
          )}
          {items.some((item) => item && item !== "separator") && (
            <Menu
              trigger={<IconButton ref={ref} icon={MoreHorizontal} label={t("More")} plainTip />}
              items={items}
            />
          )}
        </>
      }
      tools={
        <Segmented<Tab>
          label={t("Show")}
          value={now}
          onChange={(v) => {
            if (now === "tables" || v === "tables") {
              go("/agents/" + encodeURIComponent(id) + (v === "about" ? "" : "?tab=" + v), { replace: true });
            } else setTab(v === "about" ? null : v);
          }}
          options={[
            { value: "about", label: t("About") },
            ...(owner
              ? [
                  { value: "preferences" as const, label: t("Preferences") },
                  { value: "notifications" as const, label: t("Notifications") },
                ]
              : []),
            { value: "may", label: t("What it may do") },
            { value: "work", label: t("Work") },
            { value: "knows", label: t("What it knows") },
            ...(tables ? [{ value: "tables" as const, label: t("Agent tables") }] : []),
            ...(browse ? [{ value: "files" as const, label: t("Files") }] : []),
            { value: "details", label: t("Details") },
          ]}
        />
      }
    >
      {controls.panels}
      {now === "about" ? (
        <AgentAbout key={a.workspace_id + "/" + a.id} a={a} />
      ) : now === "preferences" ? (
        <AgentPreferences key={a.workspace_id + "/" + a.id} agent={a} />
      ) : now === "notifications" ? (
        <AgentNotifications key={a.workspace_id + "/" + a.id} agent={a} />
      ) : now === "may" ? (
        <Powers a={a} />
      ) : now === "work" ? (
        <Work a={a} />
      ) : now === "tables" ? (
        tables ? (
          <AgentRecords key={tables} agent={a} />
        ) : (
          <Empty title={t("Agent settings are unavailable here.")} />
        )
      ) : now === "files" ? (
        browse ? (
          <AgentFiles key={id + ":" + browse} agent={a} dir={browse} />
        ) : q.error ? (
          <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
        ) : (
          <Empty title={t("Agent files are unavailable here.")} />
        )
      ) : now === "details" ? (
        <Details key={a.id} a={a} />
      ) : (
        <Knows agent={a} />
      )}
    </Page>
  );
}

/** Changes are kept as they are made: choices at once, words when leaving the field. */
export function AgentAbout({ a }: { a: Agent }) {
  const update = useAction("agents.update");
  // What an agent is told and may do is the owner's to change (`agents.update` counts it as Admin).
  const owner = useOwner();
  if (owner === false) return <AboutRead a={a} />;
  const save = (change: AgentUpdate) =>
    update.mutate({ id: a.id, ...change }, { onSuccess: () => toast(t("Saved")) });
  return (
    <div>
      <div className="mb-10 flex flex-col gap-4">
        {!a.lead && (
          <div className="flex gap-3 narrow:flex-col">
            <ProfileField a={a} field="name" className="flex-1" label={t("Name")} />
            <ProfileField a={a} field="role" className="flex-1" label={t("Job")} />
          </div>
        )}
        <ProfileField a={a} field="description" label={t("What it is for")} />
        <ProfileField a={a} field="instructions" label={t("How it should work")} />
        <ProfileRequest agent={a} />
        {owner && <SharedGuidance agent={a} />}
      </div>
      {owner && a.state !== "archived" && <CheckIns a={a} />}
      <Mind a={a} onChange={save} />
      <Section title={t("While it works")}>
        <div className="flex flex-col gap-3 pt-1">
          <Switch
            label={t("Show its plan and wait for your yes before it changes anything")}
            disabled={!owner || update.isPending}
            checked={a.plan_first ?? false}
            onChange={(plan_first) => save({ plan_first })}
          />
          {a.brief_plan !== undefined && (
            <OpeningPlanSwitch
              agent={a}
              disabled={!owner || update.isPending}
              save={(brief_plan) => save({ brief_plan })}
            />
          )}
          <Switch
            label={t("Read new messages at once instead of after the work in progress")}
            checked={a.steer ?? true}
            onChange={(steer) => save({ steer })}
          />
          <Switch
            label={t("Let commands it runs use the internet")}
            checked={a.network ?? false}
            onChange={(network) =>
              // Reaching the internet is more than it had: say so before it is saved.
              void (
                network
                  ? confirm({
                      title: t("Let {name} do more?", { name: agentName(a) }),
                      about: t("Commands it runs in its folder may reach the internet."),
                      action: t("Allow it"),
                    })
                  : Promise.resolve(true)
              ).then((yes) => yes && save({ ...reviewedAccess(a), network }))
            }
          />
        </div>
      </Section>
    </div>
  );
}

/** The same, as text, for someone who works here but does not own it. */
function AboutRead({ a }: { a: Agent }) {
  const inheritsPlan = useHas("agents.opening_plans") && !a.brief_plan && !a.brief_plan_off;
  const yes = (v: boolean) => (v ? t("Yes") : t("No"));
  return (
    <div>
      <p className="mb-4 text-sm text-mute">{t("Only the owner can change this.")}</p>
      <Facts
        rows={[
          [t("Name"), agentName(a)],
          [t("Job"), a.role],
          [t("What it is for"), a.description],
          [
            t("How it should work"),
            a.instructions && <p className="whitespace-pre-wrap">{a.instructions}</p>,
          ],
          [
            t("Show its plan and wait for the owner's yes before it changes anything"),
            yes(a.plan_first ?? false),
          ],
          [
            t("Start longer work with a short plan"),
            a.brief_plan === undefined
              ? null
              : a.plan_first
                ? t("Plan approval takes priority")
                : inheritsPlan
                  ? t("Server default")
                  : yes(a.brief_plan),
          ],
          [t("Read new messages at once instead of after the work in progress"), yes(a.steer ?? true)],
          [t("Let commands it runs use the internet"), yes(a.network ?? false)],
        ]}
      />
    </div>
  );
}

/** Which AI it thinks with. Nothing to choose until one works. */
function Mind({ a, onChange }: { a: Agent; onChange: (v: AgentUpdate) => void }) {
  const { list } = useProviders();
  // The one chosen earlier stays in the list when it is out of order, so the choice is not hidden.
  const able = list.filter((p) => works(p) || (p.connected && p.id === a.provider_id));
  const usual = list.find((p) => p.default);
  const saved = a.next_ai ?? { provider_id: a.provider_id, model: a.model, effort: a.effort };
  if (a.required_ai) return <SharedAi title={t("Which AI it uses")} choice={a.required_ai} />;
  if (!able.length) return null;
  return (
    <Section title={t("Which AI it uses")}>
      <div className="pt-1">
        <ModelPick
          value={saved}
          list={able}
          usual={usual ? t("The usual one, {name}", { name: usual.name }) : t("The usual one")}
          onChange={(v) =>
            onChange({
              ai: v,
              expected_ai: saved,
            })
          }
        />
      </div>
    </Section>
  );
}

function Work({ a }: { a: Agent }) {
  const can = useCan();
  const runs = useOp("runs.list", { agent_id: a.id, limit: 100 });
  return (
    <Load
      query={runs}
      empty={
        <Empty
          title={t("{name} has not done anything yet", { name: agentName(a) })}
          action={
            !a.hidden &&
            a.state !== "archived" &&
            can("conversations.create") &&
            can("messages.send") && (
              <Button onClick={() => go(`/chat/new?with=${a.id}`)}>{t("Give it something to do")}</Button>
            )
          }
        />
      }
    >
      {(list) => (
        <List>
          {list.map((r) => (
            <Row
              key={r.id}
              title={r.title}
              sub={r.error?.message}
              meta={
                <>
                  <StateLabel state={r.state} />
                  {r.started_at && r.ended_at && (
                    <span className="w-16 text-right">{duration(r.ended_at - r.started_at)}</span>
                  )}
                  <Time at={r.ended_at ?? r.created_at} className="w-20 text-right" />
                </>
              }
              to={`/chat/${r.conversation_id}`}
            />
          ))}
        </List>
      )}
    </Load>
  );
}
