import { t, tn } from "@/i18n";
import { Button, Select } from "@/kit";
import { changeKind, type ChangeFilter, type Result } from "./results";

export function changeDescription(item: Extract<Result, { kind: "change" }>) {
  const change = operation(item);
  if (item.ended === "stopped") return t("{change} · Reply stopped", { change });
  if (item.ended === "failed") return t("{change} · Reply failed", { change });
  return change;
}

function operation(item: Extract<Result, { kind: "change" }>) {
  switch (item.status) {
    case "save":
      return t("File saved");
    case "move":
      return t("Moved or renamed");
    case "copy":
      return t("File copied");
    case "restore":
      return t("File restored");
    case "folder":
      return t("Folder confirmed");
    case "removed":
      return t("Moved to trash");
    case "draft":
      return t("Saved as a draft");
    case "withheld":
      return t("Unavailable for delivery");
    default:
      return t("Change reported, version unknown");
  }
}

export function ChangeFilters({
  items,
  found,
  agent,
  action,
  choose,
  actor,
}: {
  items: Result[];
  found: Result[];
  agent: string;
  action: ChangeFilter;
  choose: (agent: string, action: ChangeFilter) => void;
  actor: (sender: Result["sender"]) => string;
}) {
  const agents = new Map<string, string>();
  const actions = new Set<ChangeFilter>();
  for (const item of items) {
    const kind = changeKind(item);
    if (!kind || item.sender.kind !== "agent") continue;
    agents.set(item.sender.agent_id, actor(item.sender));
    actions.add(kind);
  }
  const labels: Record<ChangeFilter, string> = {
    all: t("All changes"),
    save: t("Saved files"),
    move: t("Moves and renames"),
    copy: t("Copies"),
    restore: t("Restored files"),
    removed: t("Moved to trash"),
    draft: t("Saved as a draft"),
    withheld: t("Unavailable for delivery"),
    folder: t("Folder requests"),
    reported: t("Reported paths"),
  };
  const replies = new Set(found.map((item) => item.message));
  return (
    <div className="mt-3 space-y-2">
      <div className="flex flex-wrap gap-2">
        {(agents.size > 1 || agent) && (
          <Select
            label={t("Agent")}
            className="min-w-32 flex-1"
            value={agent || "all"}
            onChange={(v) => choose(v === "all" ? "" : v, action)}
            options={[
              { value: "all", label: t("All agents") },
              ...Array.from(agents, ([value, label]) => ({ value, label })),
            ]}
          />
        )}
        <Select<ChangeFilter>
          label={t("File action")}
          className="min-w-36 flex-1"
          value={action}
          onChange={(v) => choose(agent, v)}
          options={(Object.keys(labels) as ChangeFilter[])
            .filter((value) => value === "all" || value === action || actions.has(value))
            .map((value) => ({ value, label: labels[value] }))}
        />
        {(agent || action !== "all") && (
          <Button size="sm" kind="ghost" onClick={() => choose("", "all")}>
            {t("Clear filters")}
          </Button>
        )}
      </div>
      <p className="text-sm text-fg2" role="status">
        {replies.size > 0 && <>{tn(replies.size, "1 matching reply", "{n} matching replies")} · </>}
        {t("A file can change even if a reply stops. Reported paths have no verified version.")}
      </p>
    </div>
  );
}
