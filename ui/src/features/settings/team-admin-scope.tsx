import { useState } from "react";
import type { AdminCandidate, AgentLevel, Role, TeamAdminReview } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox, Input, Time } from "@/kit";
import { agentLevelOptions } from "./device-agents";

// Older engines only offer the saved two-person team.
export type Target = {
  device_id: string;
  member: string;
  team_member: boolean;
  role: Role;
  created_at: number;
  includes_future: boolean;
  roles?: string[];
  identity?: string;
  revision?: string;
  agents: { id: string; name: string; level: AgentLevel; archived: boolean }[];
};
export type Review = Omit<TeamAdminReview, "targets" | "current_targets"> & {
  targets?: Target[];
  current_targets?: Target[] | null;
};
export type Choices = Record<string, string[]>;

export function availableTargets(review: Review, candidate: AdminCandidate) {
  return (review.targets ?? [])
    .filter((d) => d.device_id !== candidate.device_id && (!d.team_member || d.member === candidate.teammate))
    .map((d) => ({ ...d, agents: d.agents.filter((a) => a.level !== "none") }))
    .filter((d) => d.agents.length);
}

export function chosenTargets(targets: Target[], choices: Choices) {
  return targets
    .map((d) => ({ ...d, agents: d.agents.filter((a) => choices[d.device_id]?.includes(a.id)) }))
    .filter((d) => d.agents.length);
}

// A removed and later restored device must be picked again explicitly.
export function retainedChoices(available: Target[], prior: Target[]): Choices {
  return grants(
    prior.filter((old) =>
      available.some((d) => d.device_id === old.device_id && d.identity === old.identity),
    ),
  );
}

export function grants(targets: Target[]): Choices {
  return Object.fromEntries(targets.map((d) => [d.device_id, d.agents.map((a) => a.id)]));
}

export function AdminScope({
  targets,
  edit,
}: {
  targets: Target[];
  edit?: { choices: Choices; change: (value: Choices) => void };
}) {
  const [search, setSearch] = useState("");
  const query = search.trim().toLocaleLowerCase();
  const visible =
    edit && query
      ? targets
          .map((d) => ({
            ...d,
            agents: d.agents.filter((a) =>
              [d.member, d.device_id.slice(-6), a.name, a.id.slice(-6)].some((text) =>
                text.toLocaleLowerCase().includes(query),
              ),
            ),
          }))
          .filter((d) => d.agents.length)
      : targets;
  const levels = new Map(agentLevelOptions(true).map((o) => [o.value, o.label]));
  return (
    <div className="space-y-3 wrap-anywhere">
      {edit && (
        <p>{t("Check who uses each device. Select the agents this admin can limit on that device.")}</p>
      )}
      {edit && targets.reduce((n, d) => n + d.agents.length, 0) > 8 && (
        <>
          <Input
            type="search"
            aria-label={t("Find a teammate, device or agent")}
            placeholder={t("Find a teammate, device or agent")}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <p role="status" className="text-sm text-fg2">
            {t("Devices selected across all results · {count}", {
              count: chosenTargets(targets, edit.choices).length,
            })}
          </p>
          {!visible.length && <p>{t("No matches")}</p>}
        </>
      )}
      {visible.map((d) => {
        const selected = edit?.choices[d.device_id] ?? [];
        return (
          <fieldset className="min-w-0 border-t border-line pt-2" key={d.device_id}>
            <legend className="font-medium">
              <bdi>{d.member}</bdi> · {d.device_id.slice(-6)} ·{" "}
              {d.role === "viewer" ? t("Viewer") : t("Member")}
            </legend>
            <p className="text-sm text-fg2">
              {d.team_member ? t("Confirmed team member") : t("Paired device in this workspace")} ·{" "}
              <Time at={d.created_at} />
            </p>
            {!!d.roles?.length && (
              <p className="text-sm">
                {t("Custom roles")} · {d.roles.join(", ")}
              </p>
            )}
            <p className="text-sm text-fg2">
              {d.includes_future ? t("Currently includes new agents") : t("New agents already hidden")}
            </p>
            {d.agents.map((a) => {
              const label = [a.name, a.id.slice(-6), a.archived && t("Archived"), levels.get(a.level)]
                .filter(Boolean)
                .join(" · ");
              return (
                <div key={a.id} className="py-1 text-sm">
                  {edit ? (
                    <Checkbox
                      checked={selected.includes(a.id)}
                      label={label}
                      onChange={(on) =>
                        edit.change({
                          ...edit.choices,
                          [d.device_id]: on ? [...selected, a.id] : selected.filter((id) => id !== a.id),
                        })
                      }
                    />
                  ) : (
                    <bdi>{label}</bdi>
                  )}
                </div>
              );
            })}
          </fieldset>
        );
      })}
    </div>
  );
}
