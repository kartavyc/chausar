import { UsersRound } from "lucide-react";
import { useOp } from "@/engine";
import { agentName, cleanName } from "@/features/agents/names";
import { useAgents, identityColour } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { avatarColours } from "@/kit/avatar";

/** Profiles can have identical names, including a personal one called Shared.
 * Disambiguate those everywhere, even when there's no shared profile yet. */
export function useTabProfiles() {
  const query = useOp("browser.profiles", {}, { topics: ["browser_profiles"] });
  const { byId } = useAgents();
  const profiles = query.data ?? [];
  const shared = profiles.find((p) => p.kind === "shared");
  const sharedLabel = t("Shared");
  const items = [
    { value: shared?.id ?? "shared", label: sharedLabel },
    ...profiles
      .filter((p) => p.kind === "named" || p.kind === "agent")
      .map((p) => ({
        value: p.id,
        label:
          p.kind === "agent" && p.agent_id && p.name === "Agent " + p.agent_id
            ? agentName(byId.get(p.agent_id), { always: true })
            : cleanName(p.name) || t("Unnamed profile"),
      })),
  ];
  const names = new Set<string>();
  const repeated = new Set<string>();
  for (const item of items) {
    if (names.has(item.label)) repeated.add(item.label);
    names.add(item.label);
  }
  const options = items.map((x) =>
    repeated.has(x.label) && x.value !== "shared" ? { ...x, label: x.label + " · " + x.value.slice(-6) } : x,
  );
  const labels = new Map(options.map((x) => [x.value, x.label]));
  return {
    query,
    options,
    shared: shared?.id,
    get: (id: string) => profiles.find((p) => p.id === id),
    label: (id: string) => labels.get(id) ?? t("Profile unavailable"),
  };
}

/** A colour helps glance between tabs. Keep the name and any distinguishing suffix visible. */
export function ProfileLabel({ id, label, shared }: { id: string; label: string; shared: boolean }) {
  const colour = avatarColours.find((c) => c.hex === identityColour(id))!.token;
  const suffix = " · " + id.slice(-6);
  const duplicate = label.endsWith(suffix);
  return (
    <span className="inline-flex min-w-0 max-w-full items-center gap-1.5 align-bottom" title={label}>
      {shared ? (
        <UsersRound size={14} className="shrink-0 text-fg2" aria-hidden />
      ) : (
        <span
          aria-hidden
          className="size-2 shrink-0 rounded-full"
          style={{ backgroundColor: "var(--" + colour + ")" }}
        />
      )}
      <bdi className="min-w-0 truncate">{duplicate ? label.slice(0, -suffix.length) : label}</bdi>
      {duplicate && (
        <bdi className="shrink-0 text-xs text-fg2" dir="ltr">
          {suffix}
        </bdi>
      )}
    </span>
  );
}
