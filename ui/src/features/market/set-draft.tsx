import { useEffect, useState } from "react";
import { Layers } from "lucide-react";
import { asError, useCall, useHasAll, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { hasSkill } from "@/features/agents/skill-access";
import { SkillWindow } from "@/features/agents/skills";
import { Face, useAgents } from "@/features/agents/use-agents";
import { useDraftKey } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Select, Waiting, store, useStore } from "@/kit";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { Task, target, type SkillJob } from "./assignment";
import { ours } from "./catalog-hi";
import type { Detail } from "./words";

type Item = { d: Detail; link: string };
type Props = {
  setId: string;
  partial: boolean;
  items: Item[];
  example: string;
  open: (link: string) => void;
  close: () => void;
};
type Review =
  | { job: SkillJob }
  | { issue: string; item: Item; skill?: string }
  | { error: ReturnType<typeof asError>; item: Item };
type Call = ReturnType<typeof useCall>;

// The preview is the built-in text. A renamed, replaced or edited local
// copy can still be used on its own, never as if we had previewed it here.
async function check(call: Call, item: Item, workspace: string, signal: AbortSignal): Promise<Review> {
  const { d } = item;
  try {
    const installation = d.installed!.installation;
    const x = await call("market.installation", { installation }, signal);
    const id = target(x);
    if (
      x.id !== d.id ||
      x.kind !== "skill" ||
      x.installation !== installation ||
      !id ||
      x.version !== d.version ||
      x.version !== d.installed!.version
    )
      return { item, issue: t("Review this package and finish setup before using it with the set.") };
    const skill = await call("skills.get", { id }, signal);
    if (skill.workspace_id !== workspace || skill.id !== id || skill.state !== "active" || !skill.current)
      return { item, issue: t("This skill is unavailable. Check the installed package.") };
    if (
      skill.name !== d.id ||
      skill.origin !== "market:skill/" + d.id ||
      skill.current.version !== x.items.find((m) => m.id === id && m.kind === "skill")?.version ||
      skill.current.files.length ||
      skill.current.body.trim() !== d.skill_md?.replace(/^---\n[\s\S]*?\n---\n+/, "").trim()
    )
      return {
        item,
        skill: id,
        issue: t("The installed instructions differ from this set. Review and use this skill separately."),
      };
    return { job: { d, x, skill } };
  } catch (error) {
    return { item, error: asError(error) };
  }
}

const access = [
  "skills.get",
  "market.installation",
  "agents.list",
  "agents.get",
  "messages.start_with_skills",
] as const;
export function SetDraft(props: Props) {
  const can = useCan();
  const supported = useHasAll(access);
  if (!supported)
    return <p className="text-sm text-fg2">{t("Update Chausar to start a chat with a skill set.")}</p>;
  if (!access.every(can))
    return (
      <p className="text-sm text-fg2">
        {t("Ask the owner for access to the installed skills and chat to use this set.")}
      </p>
    );
  return <ReviewSet {...props} />;
}

function ReviewSet({ setId, partial, items, example, open, close }: Props) {
  const call = useCall();
  const ws = useWorkspace();
  const { team, query } = useAgents();
  const mayUse = useAgentAccess();
  const owner = useOwner();
  const [inspected, show] = useState<string | null>(null);
  const [review, set] = useState<{ items: Item[]; rows: Review[] }>();
  const checked = review?.items === items ? review.rows : undefined;
  const [retry, again] = useState(0);
  const setArea = ["market-set", setId, ...(partial ? items.map(({ d }) => d.id) : [])].join("/");
  const key = useDraftKey(setArea);
  const [settings] = useState(() => store<{ agent?: string }>("chausar.market.recipient." + key, {}));
  const chosen = useStore(settings, (v) => v.agent);
  const choose = (id: string) => settings.set({ agent: id });
  useEffect(() => {
    const controller = new AbortController();
    void Promise.all(items.map((item) => check(call, item, ws.id, controller.signal))).then((rows) => {
      if (!controller.signal.aborted) set({ items, rows });
    });
    return () => controller.abort();
  }, [call, ws.id, items, retry]);
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!checked || !query.data) return <Waiting rows={2} />;
  const issues = checked.flatMap((r) => ("job" in r ? [] : [r]));
  const jobs = checked.flatMap((r) => ("job" in r ? [r.job] : []));
  const [first, ...rest] = jobs;
  const agents = team.filter((a) => a.workspace_id === ws.id && a.state === "active" && !a.hidden);
  const allowed = agents.filter((a) => mayUse([a.id], "chat") && jobs.every((j) => hasSkill(a, j.skill)));
  const agent = chosen ? allowed.find((a) => a.id === chosen) : (allowed.find((a) => a.lead) ?? allowed[0]);
  const label = (a: (typeof agents)[number]) => {
    const name = agentName(a);
    return agents.some((b) => b.id !== a.id && agentName(b) === name) ? name + " · " + a.id.slice(-6) : name;
  };
  return (
    <section aria-label={t("Use together")} className="space-y-3 rounded-xl border border-line bg-wash p-3.5">
      <h4 className="flex items-center gap-2 font-semibold">
        <Layers size={17} aria-hidden />
        {t("Use together")}
      </h4>
      {issues.length || !first ? (
        <>
          {issues.map((r) => (
            <div key={r.item.d.id} className="space-y-1 text-sm">
              <p className="font-medium">{ours(true, r.item.d.title)}</p>
              {"error" in r ? <ErrorNote error={r.error} /> : <p>{r.issue}</p>}
              {"skill" in r && r.skill ? (
                <Button size="sm" onClick={() => show(r.skill!)}>
                  {t("View skill")}
                </Button>
              ) : (
                <Button size="sm" onClick={() => open(r.item.link)}>
                  {t("Review package")}
                </Button>
              )}
            </div>
          ))}
          <Button
            size="sm"
            onClick={() => {
              set(undefined);
              again((n) => n + 1);
            }}
          >
            {t("Check again")}
          </Button>
        </>
      ) : !allowed.length ? (
        <>
          <p className="text-sm text-fg2">
            {owner
              ? t(
                  "No active agent can use the whole set. Review who can use each skill or try one separately.",
                )
              : t("Ask the owner to give one active agent access to all these skills.")}
          </p>
          <div className="flex flex-wrap gap-2">
            {jobs.map((j) => (
              <Button size="sm" key={j.skill.id} onClick={() => show(j.skill.id)}>
                {ours(true, j.d.title)}
              </Button>
            ))}
          </div>
        </>
      ) : (
        <>
          <Field label={t("Ask an agent with access")}>
            <div className="flex items-center gap-2">
              {agent && <Face agent={agent} size={26} />}
              <Select
                className="flex-1"
                value={agent?.id ?? ""}
                onChange={choose}
                placeholder={t("Choose an agent")}
                options={allowed.map((a) => ({ value: a.id, label: label(a) }))}
              />
            </div>
          </Field>
          {agent ? (
            <Task
              key={agent.id}
              a={agent}
              jobs={[first, ...rest]}
              group={{ area: setArea, example, recipient: label(agent), choose: () => choose(agent.id) }}
              leave={close}
            />
          ) : (
            <p className="text-sm text-fg2">{t("This agent is no longer available.")}</p>
          )}
        </>
      )}
      {inspected && <SkillWindow id={inspected} onClose={() => show(null)} />}
    </section>
  );
}
