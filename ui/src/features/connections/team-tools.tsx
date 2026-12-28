import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import type { McpChosenTool, McpTeamToolPolicy } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, List, Load, Row, Section } from "@/kit";
import { useOwner } from "@/shell/role";
import { effectWords } from "./words";

export function TeamTools() {
  const owner = useOwner();
  const supported = useHasAll(["mcp.team_tool_policies", "mcp.set_team_tools"]);
  const query = useOp(
    "mcp.team_tool_policies",
    {},
    {
      enabled: owner === true && supported,
      topics: ["mcp_offers", "mcp_servers", "workspaces", "devices"],
    },
  );
  const [editing, setEditing] = useState<McpTeamToolPolicy | null>(null);
  if (!owner || !supported || (!query.data?.length && !query.error)) return null;
  return (
    <Section title={t("Team tool limits")}>
      <p className="text-fg2">
        {t(
          "These limits apply to this saved team's workspaces. Each workspace can also choose a narrower list.",
        )}
      </p>
      <Load query={query}>
        {(policies) => (
          <List>
            {policies.map((policy) => (
              <Row
                key={policy.id}
                title={policy.title}
                sub={
                  policy.selected === null
                    ? t("All offered tools allowed")
                    : t("{n} tool choices", { n: policy.selected.length })
                }
                onOpen={() => setEditing(policy)}
              />
            ))}
          </List>
        )}
      </Load>
      {editing && (
        <EditTeamTools
          key={`${editing.team_id}:${editing.id}:${editing.version}`}
          policy={editing}
          onClose={() => setEditing(null)}
          refresh={async () => {
            const result = await query.refetch();
            setEditing(
              result.data?.find((p) => p.team_id === editing.team_id && p.id === editing.id) ?? null,
            );
          }}
        />
      )}
    </Section>
  );
}

export function initialTeamChoices(policy: McpTeamToolPolicy): McpChosenTool[] {
  return policy.selected ?? policy.tools.map(({ name, definition }) => ({ name, definition }));
}

function EditTeamTools({
  policy,
  onClose,
  refresh,
}: {
  policy: McpTeamToolPolicy;
  onClose: () => void;
  refresh: () => Promise<void>;
}) {
  const client = useQueryClient();
  const [chosen, setChosen] = useState(() => initialTeamChoices(policy));
  const [reset, setReset] = useState(policy.selected === null);
  const save = useAction("mcp.set_team_tools", {
    quiet: true,
    onSuccess: () => {
      void client.invalidateQueries({
        predicate: (q) =>
          ["mcp.team_tool_policies", "mcp.offers", "mcp.offered", "mcp.list"].includes(String(q.queryKey[0])),
      });
      onClose();
    },
  });
  const conflict = save.error?.code === "conflict";
  const missing = chosen.filter(
    (c) => !policy.tools.some((tool) => tool.name === c.name && tool.definition === c.definition),
  );
  const toggle = (name: string, definition: string, on: boolean) =>
    setChosen((current) => {
      const rest = current.filter((c) => c.name !== name);
      return on ? [...rest, { name, definition }] : rest;
    });
  return (
    <Dialog
      open
      title={t("Review team tools for {name}", { name: policy.title })}
      about={t(
        "This limit covers this saved team's workspaces. Workspace choices and other permissions still apply.",
      )}
      onOpenChange={(open) => !open && !save.isPending && onClose()}
      width="lg"
      actions={
        <>
          <Button disabled={save.isPending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={save.isPending || conflict || (!reset && missing.length > 0)}
            onClick={() =>
              save.mutate(
                {
                  team_id: policy.team_id,
                  id: policy.id,
                  seen: policy.version,
                  tools: reset ? null : chosen,
                },
                { onError: () => void client.invalidateQueries({ queryKey: ["mcp.team_tool_policies"] }) },
              )
            }
          >
            {t("Save team limit")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p>
          {t(
            "Review the offered tools and choose which the team may use. An empty selection blocks all tools.",
          )}
        </p>
        <Checkbox
          label={t("Allow the full fixed offer")}
          checked={reset}
          disabled={save.isPending || conflict}
          onChange={setReset}
        />
        <List>
          {policy.tools.map((tool) => (
            <Row
              key={tool.name}
              stack
              title={
                <Checkbox
                  label={tool.name}
                  checked={
                    reset || chosen.some((c) => c.name === tool.name && c.definition === tool.definition)
                  }
                  disabled={reset || save.isPending || conflict}
                  onChange={(on) => toggle(tool.name, tool.definition, on)}
                />
              }
              sub={
                <>
                  {tool.description}
                  <span className="block">
                    {tool.effect ? effectWords(tool.effect) : t("Counts as sending until you choose.")}
                  </span>
                  {chosen.some((c) => c.name === tool.name && c.definition !== tool.definition) && (
                    <span className="block">{t("Changed since you chose it")}</span>
                  )}
                </>
              }
            />
          ))}
        </List>
        {missing.length > 0 && !reset && (
          <div>
            <p>
              {t(
                "Earlier choices no longer match the offer. Remove them or choose the full offer before saving.",
              )}
            </p>
            {missing.map((c) => (
              <Checkbox
                key={`${c.name}:${c.definition}`}
                label={t("Keep earlier choice: {name}", { name: c.name })}
                checked
                disabled={save.isPending || conflict}
                onChange={() => setChosen((current) => current.filter((x) => x !== c))}
              />
            ))}
          </div>
        )}
        {save.error && <ErrorNote error={save.error} />}
        {conflict && (
          <Button size="sm" onClick={() => void refresh()}>
            {t("Review latest team limits")}
          </Button>
        )}
      </div>
    </Dialog>
  );
}
