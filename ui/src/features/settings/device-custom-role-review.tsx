import type { Agent, AgentLevel } from "@/contracts";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { agentLevelOptions } from "./device-agents";
import type { RoleLevels } from "./device-custom-role-levels";

export function ScopeReview({
  agents,
  levels,
  before,
}: {
  agents: Pick<Agent, "id" | "name">[];
  levels: RoleLevels;
  before?: RoleLevels;
}) {
  const labels = new Map(agentLevelOptions(true).map(({ value, label }) => [value, label]));
  const ids = new Set([...Object.keys(levels), ...Object.keys(before ?? {})]);
  const names = new Map(agents.map(({ id, name }) => [id, name]));
  const ordered = [...agents.map(({ id }) => id).filter((id) => ids.delete(id)), ...ids];
  const rows = ordered.flatMap((id) => {
    const oldLevel = levelFor(before, id);
    const level = levelFor(levels, id);
    return oldLevel === "none" && level === "none" ? [] : [{ id, oldLevel, level }];
  });
  return (
    <div className="space-y-1">
      {!!rows.length && (
        <ul className="list-inside list-disc space-y-1 text-sm wrap-anywhere">
          {rows.map(({ id, oldLevel, level }) => (
            <li key={id}>
              {names.get(id) ?? t("Unavailable agent")} · {labels.get(level)}
              {before && oldLevel !== level && (
                <span className="text-fg2">
                  {" "}
                  {t("(previously {level})", { level: labels.get(oldLevel) ?? "" })}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      <p className="text-sm text-fg2">
        {rows.some(({ level }) => level !== "none")
          ? t("All other agents stay hidden, including new agents.")
          : t("Agent access in this workspace will be closed.")}
      </p>
    </div>
  );
}

function levelFor(levels: RoleLevels | undefined, id: string): AgentLevel {
  return levels && Object.hasOwn(levels, id) ? (levels[id] ?? "none") : "none";
}

export function RoleReviewIssue({
  stale,
  error,
  refresh,
}: {
  stale: boolean;
  error: EngineError | null;
  refresh: () => void;
}) {
  const refreshAction = <Button onClick={refresh}>{t("Refresh roles")}</Button>;
  if (stale || error?.code === "conflict") {
    return (
      <ErrorNote
        error={{ message: t("Role or device access changed. Refresh and review again.") }}
        action={refreshAction}
      />
    );
  }
  return error && <ErrorNote error={error} action={refreshAction} />;
}
