import { useState } from "react";
import type { ComputerEntry } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { agentName, cleanName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, List, Load, Row, Section, Status, Switch, Time } from "@/kit";

function action(key: string) {
  const names: Record<string, string> = {
    press: t("Pressed a control"),
    set_value: t("Filled in a field"),
    click: t("Clicked"),
    type: t("Typed"),
    key: t("Pressed a key"),
    menu: t("Chose a menu command"),
    scroll: t("Scrolled"),
    launch: t("Opened an app"),
    tree: t("Read the controls"),
    menus: t("Read the menus"),
    show: t("Pointed out a control"),
    screenshot: t("Took a picture"),
    live_requested: t("Requested a live view"),
    live_allowed: t("Allowed a 15-second live view"),
    live_started: t("Shared the first live picture"),
    view_requested: t("Requested a window picture"),
    view_allowed: t("Allowed one picture"),
    view_collected: t("Shared a window picture"),
    view_denied: t("Declined window sharing"),
    view_expired: t("Window sharing expired"),
    view_ended: t("Stopped window sharing"),
    stop: t("Stopped"),
    hand_over: t("Handed to you"),
    hand_back: t("Handed back"),
    owner_took_over: t("You took control."),
    release: t("Released control"),
    reset: t("Allowed control again"),
    idle: t("Released after a minute of inactivity"),
    restart: t("Released on restart"),
    revoked: t("Stopped when app access was removed"),
  };
  return names[key] ?? t("Computer action");
}

function outcome(value: string) {
  switch (value) {
    case "done":
      return t("Done");
    case "failed":
      return t("Failed");
    case "permission missing":
      return t("Permission missing");
    case "unchanged":
      return t("No change detected");
    default:
      return t("Outcome unknown");
  }
}

function who(h: ComputerEntry, byId: ReturnType<typeof useAgents>["byId"]) {
  switch (h.actor) {
    case "owner":
      return t("You");
    case "agent":
      return agentName(byId.get(h.agent_id ?? ""), { always: true });
    case "workflow":
      return t("Workflow");
    case "system":
      return "Chausar";
    default:
      return t("Unknown");
  }
}

function compactAction(h: ComputerEntry) {
  // A failed attempt must not be described as a completed send or click.
  if (h.outcome === "done" || h.outcome === "unchanged") return action(h.action);
  switch (h.action) {
    case "menu":
      return t("Menu command");
    case "key":
      return t("Key press");
    case "click":
      return t("Mouse click");
    case "press":
      return t("Control press");
    case "set_value":
      return t("Field entry");
    case "scroll":
      return t("Scroll");
    case "type":
      return t("Text entry");
    default:
      return t("Computer action");
  }
}

export function LastAction({ since }: { since?: number | null }) {
  const list = useOp("computer.activity", { problems: false }, { topics: ["computer_actions"] });
  const item = list.data?.items.find(
    (row) => !["hand_over", "owner_took_over", "hand_back"].includes(row.action),
  );
  if (!item || since == null || item.at < since) return null;
  return (
    <p className="mt-2 text-sm text-fg2">
      {t("Latest activity")} · {compactAction(item)} · {outcome(item.outcome)} · <Time at={item.at} />
    </p>
  );
}

export function Activity() {
  const available = useHas("computer.activity");
  const { byId } = useAgents();
  const [problems, setProblems] = useState(false);
  const [pages, setPages] = useState<number[]>([]);
  const before = pages.at(-1);
  const list = useOp("computer.activity", { problems, before }, { topics: ["computer_actions"] });
  if (!available) return null;
  return (
    <Section title={t("What was done")}>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <p className="max-w-sm text-sm text-fg2">
          {t("This workspace only. Typed words, keys, handover notes and pictures stay out of this list.")}
        </p>
        <Switch
          label={t("Needs review only")}
          checked={problems}
          onChange={(on) => {
            setPages([]);
            setProblems(on);
          }}
        />
      </div>
      <Load query={list}>
        {(report) => (
          <>
            {report.items.length ? (
              <List>
                {report.items.map((h) => (
                  <Row
                    key={h.id}
                    title={compactAction(h)}
                    sub={[who(h, byId), cleanName(h.app)].filter(Boolean).join(" · ")}
                    meta={
                      <div className="flex max-w-40 flex-col items-end gap-1 text-xs">
                        <Status
                          tone={h.outcome === "done" ? "done" : h.outcome === "failed" ? "trouble" : "needs"}
                        >
                          {outcome(h.outcome)}
                        </Status>
                        <Time at={h.at} />
                      </div>
                    }
                  />
                ))}
              </List>
            ) : (
              <p className="text-fg2">{problems ? t("No issues recorded.") : t("Nothing yet.")}</p>
            )}
            {(pages.length > 0 || report.before != null) && (
              <div className="mt-3 flex flex-wrap justify-end gap-2">
                {pages.length > 1 && (
                  <Button size="sm" kind="plain" onClick={() => setPages([])}>
                    {t("Latest activity")}
                  </Button>
                )}
                {pages.length > 0 && (
                  <Button size="sm" onClick={() => setPages((p) => p.slice(0, -1))}>
                    {t("Newer activity")}
                  </Button>
                )}
                {report.before != null && (
                  <Button size="sm" onClick={() => setPages([...pages, report.before!])}>
                    {t("Older activity")}
                  </Button>
                )}
              </div>
            )}
          </>
        )}
      </Load>
    </Section>
  );
}
