import { CreativeLaunch } from "./creative-starts";
import { ours } from "./catalog-hi";
import { useState } from "react";
import { useAction } from "@/engine";
import { SkillWindow } from "@/features/agents/skills";
import { t } from "@/i18n";
import { Button, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useAgentAccess, useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { type Installed, type Listing } from "./words";

/** Resolve the object the engine created, never a similarly named object or the catalogue id.
 * Resolve only on click in the list. The open detail already has its installation. */
export function Launch({ x, known, leave }: { x: Listing; known?: Installed; leave?: () => void }) {
  const [skill, setSkill] = useState<string | null>(null);
  const can = useCan();
  const access = useAgentAccess();
  const read = useAction("market.installation");
  const installed = x.installed;
  if (!installed) return null;
  const name = ours(x.identity.kind === "built_in", x.title);
  if (x.kind === "connection")
    return can("connectors.get") ? (
      <Button size="sm" onClick={() => openPanel("connector", x.id)}>
        {t("Manage")}
      </Button>
    ) : null;
  if (x.kind === "creative") return can("content.assets") ? <CreativeLaunch x={x} leave={leave} /> : null;
  if (x.kind === "playbook") return null;
  if (!can("market.installation") || installed.health.state === "broken") return null;
  const chat =
    x.kind === "agent" &&
    installed.health.state === "working" &&
    can("messages.send") &&
    can("conversations.create");
  const agent = known?.items.find((item) => item.kind === "agent");
  if (agent && !access([agent.id], chat ? "chat" : "view")) return null;
  const destination = {
    agent: chat
      ? { label: t("Chat"), open: (id: string) => go("/chat/new?with=" + encodeURIComponent(id)) }
      : can("agents.get")
        ? { label: t("Open agent"), open: (id: string) => go("/agents/" + encodeURIComponent(id)) }
        : null,
    workflow: can("workflows.get")
      ? { label: t("Open workflow"), open: (id: string) => go("/workflows/" + encodeURIComponent(id)) }
      : null,
    skill: can("skills.get") ? { label: t("View skill"), open: setSkill } : null,
    dashboard: can("dashboards.get")
      ? { label: t("Open dashboard"), open: (id: string) => go("/dashboards/" + encodeURIComponent(id)) }
      : null,
    mcp: can("mcp.list") ? { label: t("Manage"), open: (id: string) => openPanel("mcp", id) } : null,
  }[x.kind];
  if (!destination) return null;
  const launch = (data: Installed) => {
    const item = data.items.find((i) => i.kind === x.kind);
    if (
      !item ||
      data.id !== x.id ||
      data.kind !== x.kind ||
      data.installation !== installed.installation ||
      (x.kind === "agent" &&
        (!access([item.id], chat ? "chat" : "view") || (chat && data.health.state !== "working"))) ||
      data.health.state === "broken"
    ) {
      toast(t("Check the installation before opening it."));
      return;
    }
    if (x.kind !== "skill") leave?.();
    destination.open(item.id);
  };
  return (
    <>
      <Button
        size="sm"
        aria-label={destination.label + " · " + name}
        busy={read.isPending}
        onClick={() => {
          if (known && x.kind !== "agent") launch(known);
          else read.mutate({ installation: installed.installation }, { onSuccess: launch });
        }}
      >
        {destination.label}
      </Button>
      {skill && <SkillWindow id={skill} onClose={() => setSkill(null)} />}
    </>
  );
}
