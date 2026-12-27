import { useState } from "react";
import { useAction, useOp } from "@/engine";
import type { McpServer, McpTool, Policy, Rule } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, Select } from "@/kit";

type Props = { server: McpServer; tool: McpTool };
type Choice = Rule | "default";
const label = (v: Choice) =>
  ({
    default: t("Use the usual rules"),
    ask: t("Ask before using"),
    deny: t("Block this tool"),
    allow: t("Allow without asking"),
  })[v];

export function ToolAccess({ server, tool }: Props) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => setOpen(true)}>
        {t("Access for {name}", { name: tool.name })}
      </Button>
      {open && <EditAccess server={server} tool={tool} onClose={() => setOpen(false)} />}
    </>
  );
}

// Only edit rules created here. Never widen a custom permission with limits or a
// playbook rule, even if it targets the same action.
function EditAccess({ server, tool, onClose }: Props & { onClose: () => void }) {
  const rules = useOp("permissions.list", {}, { topics: ["policies"] });
  const agents = useOp("agents.list", {});
  const [agent, pick] = useState("*");
  const [choice, setChoice] = useState<Choice | null>(null);
  const save = useAction("permissions.save", { onSuccess: onClose });
  const remove = useAction("permissions.remove", { onSuccess: onClose });
  const who = agents.data?.find((a) => a.id === agent);
  const target = who?.name ?? t("All agents and workflows");
  const prefix = "MCP · " + tool.tool + " · ";
  const exact = (p: Policy) => {
    const s = p.scope;
    return (
      p.title.startsWith(prefix) &&
      p.origin === "owner" &&
      p.enabled &&
      s.tools?.length === 1 &&
      s.tools[0] === tool.tool &&
      (s.agent_ids ?? []).join() === (agent === "*" ? "" : agent) &&
      !s.workflow_ids?.length &&
      !s.recipients?.length &&
      !s.connectors?.length &&
      !Object.values(p.limits).some((v) => v != null) &&
      (p.rule === "allow"
        ? !!tool.access_id &&
          s.object_ids?.length === 1 &&
          s.object_ids[0] === tool.access_id &&
          s.effects?.length === 1 &&
          s.effects[0] === tool.effect
        : !s.effects?.length && !s.object_ids?.length)
    );
  };
  const matching = rules.data?.filter(exact) ?? [];
  const current = matching[0];
  const active = choice ?? current?.rule ?? "default";
  const busy = save.isPending || remove.isPending;
  const options: Choice[] = ["default", "ask", "deny"];
  // A classification comes from the owner. Server hints alone never enable a grant.
  const canAllow = tool.classified && tool.access_id && !["spend", "admin", "delete"].includes(tool.effect);
  if (canAllow) options.push("allow");
  function apply() {
    if (busy || !choice || (agent !== "*" && !who) || matching.length > 1) return;
    if (choice === "default") {
      if (current) remove.mutate({ id: current.id });
      return;
    }
    if (choice === "allow" && (!canAllow || !tool.access_id)) return;
    save.mutate({
      id: current?.id,
      policy: {
        title: prefix + target,
        rule: choice,
        scope: {
          tools: [tool.tool],
          agent_ids: who ? [who.id] : [],
          ...(choice === "allow" && tool.access_id
            ? { object_ids: [tool.access_id], effects: [tool.effect] }
            : {}),
        },
      },
    });
  }
  return (
    <Dialog open title={t("Tool access")} onOpenChange={(v) => !v && !busy && onClose()}>
      <div className="space-y-4">
        <div className="break-words">
          {server.title} · {tool.name}
        </div>
        <Load query={agents}>
          {(rows) => (
            <Select
              label={t("Who this covers")}
              value={agent}
              disabled={busy}
              onChange={(v) => {
                pick(v);
                setChoice(null);
              }}
              options={[
                { value: "*", label: t("All agents and workflows") },
                ...rows.filter((a) => a.state !== "archived").map((a) => ({ value: a.id, label: a.name })),
              ]}
            />
          )}
        </Load>
        <Load query={rules}>
          {() => (
            <Select
              label={t("Review rule")}
              value={active}
              disabled={busy}
              onChange={setChoice}
              options={options.map((value) => ({ value, label: label(value) }))}
            />
          )}
        </Load>
        <p className="text-sm text-fg2">
          {t(
            "Other permissions still apply. A block wins. The usual rules option removes only the rule set here.",
          )}
        </p>
        {!tool.classified && <p>{t("Say what the tool does before allowing it without review.")}</p>}
        {tool.classified && !tool.access_id && <p>{t("Check the server again to enable allowances.")}</p>}
        {active === "allow" && (
          <p className="text-sm text-fg2">
            {t("This covers every input and recipient for this version of the tool, with no daily limit.")}
          </p>
        )}
        {matching.length > 1 && <p>{t("Resolve overlapping rules in Permissions first.")}</p>}
        {save.error && <ErrorNote error={save.error} />}
        {remove.error && <ErrorNote error={remove.error} />}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose} disabled={busy}>
            {t("Not now")}
          </Button>
          <Button
            kind="primary"
            busy={busy}
            disabled={
              !rules.data ||
              !agents.data ||
              !choice ||
              choice === (current?.rule ?? "default") ||
              matching.length > 1 ||
              (agent !== "*" && !who)
            }
            onClick={apply}
          >
            {t("Save rule")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
