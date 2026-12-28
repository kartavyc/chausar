import { CircleSlash } from "lucide-react";
import { useMemo, useState } from "react";
import type { DecisionRow, Policy, Rule } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import {
  Button,
  Empty,
  List,
  Load,
  Page,
  Row,
  Section,
  StateIcon,
  StateLabel,
  type StateWords,
  Time,
  toast,
} from "@/kit";
import { isAgentEmailPermission } from "@/features/agents/agent-email-policy";
import { RemoveEmailPermission } from "@/features/agents/email-permission";
import { useAgents } from "@/features/agents/use-agents";
import { useOwner } from "@/shell/role";
import { ApprovalDefaultsSection } from "./approval-defaults";
import { Grant, useWide } from "./grant";
import { MemberMailSection, useMemberMailAccess } from "./member-mail";
import { confirmMail, mailScope } from "./member-mail-policy";
import { SpendingLimitSection } from "./spending-limit";
import { actorName, limitsOf, scopeOf } from "./words";

const rules: StateWords = {
  allow: ["done", "Allowed"],
  ask: ["quiet", "Asked you"],
  // The person's own rule did its work, so this is not trouble.
  deny: ["quiet", "Not allowed", CircleSlash],
};
const kinds: [Rule, string][] = [
  ["allow", "Allowed without asking"],
  ["ask", "Always asks you"],
  ["deny", "Never allowed"],
];

/** Every standing yes and no, when each was last used, and what was decided lately. */
export default function Permissions() {
  const workspace = useWorkspace();
  const memberMail = useMemberMailAccess();
  const policies = useOp("permissions.list", {});
  const decisions = useOp("permissions.decisions", {}, { topics: ["automatic_reviews"] });
  const { byId } = useAgents();
  const nameOf = (id: string) => byId.get(id)?.name;
  const [shown, setShown] = useState(12);
  const used = useMemo(() => {
    const last = new Map<string, number>();
    for (const d of decisions.data ?? [])
      if (d.policy_id) last.set(d.policy_id, Math.max(d.at, last.get(d.policy_id) ?? 0));
    return last;
  }, [decisions.data]);
  return (
    <Page title={t("Permissions")}>
      <ApprovalDefaultsSection />
      <SpendingLimitSection />
      {memberMail && <MemberMailSection key={workspace.id} />}
      <Load
        query={policies}
        empty={
          <Section title={t("Allowed without asking")}>
            <p className="py-2 text-fg2">
              {t("Nothing yet. Choose “Always” when you answer a request, and it is listed here.")}
            </p>
          </Section>
        }
      >
        {(list) =>
          kinds.map(([rule, title]) => {
            const here = list.filter((p) => p.rule === rule && !(memberMail && mailScope(p)));
            return here.length ? (
              <Section key={rule} title={t(title)}>
                <List>
                  {here.map((p) => (
                    <Standing key={p.id} p={p} used={used.get(p.id)} nameOf={nameOf} />
                  ))}
                </List>
              </Section>
            ) : null;
          })
        }
      </Load>
      <Section title={t("Decided lately")}>
        <Load
          query={decisions}
          empty={<Empty className="py-8" title={t("Nothing has needed a decision yet")} />}
        >
          {(list) => (
            <>
              <List>
                {list.slice(0, shown).map((d, i) => (
                  <Decided key={`${d.at}${i}`} d={d} who={actorName(d.actor, nameOf)} />
                ))}
              </List>
              {list.length > shown && (
                <Button kind="ghost" className="mt-2" onClick={() => setShown(shown + 30)}>
                  {t("Show more")}
                </Button>
              )}
            </>
          )}
        </Load>
      </Section>
    </Page>
  );
}

function Standing({
  p,
  used,
  nameOf,
}: {
  p: Policy;
  used: number | undefined;
  nameOf: (id: string) => string | undefined;
}) {
  const save = useAction("permissions.save");
  const emailAgent = isAgentEmailPermission(p) ? p.scope.agent_ids?.[0] : undefined;
  const [reviewing, review] = useState(false);
  const remove = useAction("permissions.remove", {
    onSuccess: () =>
      toast({
        title: p.rule === "allow" ? t("Removed. It will ask you again.") : t("Rule removed"),
        // Undo would recreate a non-owner proposal as an owner grant.
        action: p.scope.tools?.includes(confirmMail)
          ? undefined
          : {
              label: t("Undo"),
              run: () =>
                save.mutate({
                  policy: {
                    title: p.title,
                    rule: p.rule,
                    scope: p.scope,
                    limits: p.limits,
                    enabled: p.enabled,
                  },
                }),
            },
      }),
  });
  const [open, setOpen] = useState(false);
  const owner = useOwner();
  const wide = useWide(p);
  const said = [...scopeOf(p, nameOf), ...limitsOf(p.limits)].join(" · ");
  const detail = said.charAt(0).toUpperCase() + said.slice(1);
  return (
    <Row
      title={<span className="whitespace-normal">{p.title}</span>}
      sub={
        (detail || wide) && (
          <>
            {wide && (
              <span className="flex items-center gap-1.5 font-medium text-fg">
                <StateIcon tone="needs" /> {wide}
              </span>
            )}
            {detail}
          </>
        )
      }
      onOpen={() => setOpen(!open)}
      meta={
        <>
          {!p.enabled && <StateLabel state="off" words={{ off: ["quiet", "Off"] }} />}
          <span>{used ? <Used at={used} /> : t("Not used lately")}</span>
        </>
      }
      stack
      showActions
      actions={
        // Taking a permission away is the owner's (`permissions.remove`).
        owner &&
        !mailScope(p) && (
          <Button
            size="sm"
            busy={remove.isPending}
            onClick={() => (emailAgent ? review(true) : remove.mutate({ id: p.id }))}
          >
            {t("Remove")}
          </Button>
        )
      }
    >
      {open && <Grant policy={p} className="mb-3" />}
      {owner && emailAgent && reviewing && (
        <RemoveEmailPermission
          agent={{ id: emailAgent, name: nameOf(emailAgent) ?? emailAgent }}
          policy={p}
          enabled
          close={() => review(false)}
        />
      )}
    </Row>
  );
}
const Used = ({ at }: { at: number }) => (
  <>
    {t("Used")} <Time at={at} />
  </>
);

const attemptWords = {
  allow: "Allowed",
  ask: "Asked you",
  unavailable: "Unavailable",
  malformed: "Invalid decision",
};

function Decided({ d, who }: { d: DecisionRow; who: string }) {
  const attempts = d.review?.attempts.map((result, i) =>
    t("{reviewer} · {decision}", {
      reviewer: i === 0 ? t("Primary review model") : t("Backup review model {n}", { n: i }),
      decision: t(attemptWords[result]),
    }),
  );
  return (
    <Row
      stack
      title={<span className="font-normal">{engine(d.summary) || d.tool}</span>}
      sub={[who, engine(d.because), ...(attempts ?? [])].filter(Boolean).join(" · ")}
      meta={
        <>
          <StateLabel state={d.rule} words={rules} />
          <Time at={d.at} className="w-20 text-right narrow:w-auto" />
        </>
      }
    />
  );
}
