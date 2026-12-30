import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { AccessChange, AccessScope } from "@/contracts";
import { type EngineError, opQuery, useEngine, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Input, Load, Select, Time } from "@/kit";
import { agentLevelOptions } from "./device-agents";
import { SettingTarget } from "./target";

export function AccessHistory() {
  const available = useHas("devices.history");
  const [open, show] = useState(false);
  if (!available) return null;
  return (
    <>
      <SettingTarget name="access-history">
        <Button onClick={() => show(true)}>{t("Access history")}</Button>
      </SettingTarget>
      {open && <History close={() => show(false)} />}
    </>
  );
}

function roleName(role: AccessScope["role"]) {
  return role === "owner" ? t("Owner") : role === "member" ? t("Member") : t("Viewer");
}

function describe(scope: AccessScope) {
  const rooms = scope.rooms ? scope.rooms.join(", ") : t("Every workspace");
  return [roleName(scope.role), rooms].filter(Boolean).join(" · ");
}

function scopesFor(item: AccessChange) {
  if (item.kind !== "agents") {
    return [item.prior, item.granted]
      .map((scope) => scope && describe(scope))
      .filter(Boolean)
      .join(" → ");
  }
  // Older entries listed every workspace the device could see, not the one edited.
  const scope = item.granted ?? item.prior;
  if (!scope) return "";
  if (!scope.agent_changes) return roleName(scope.role);
  const from = item.prior?.role;
  return from && from !== scope.role ? [roleName(from), describe(scope)].join(" → ") : describe(scope);
}

function agentDetails(item: AccessChange) {
  const change = item.granted?.agent_changes;
  if (!change) return [t("The workspace and individual agent permissions weren’t recorded.")];
  const labels = new Map(agentLevelOptions(true).map(({ value, label }) => [value, label]));
  const lines = change.levels.map(({ name, before, after }) =>
    t("{name} · {after} (previously {before})", {
      name,
      before: labels.get(before) ?? "",
      after: labels.get(after) ?? "",
    }),
  );
  if (change.new_agents_included != null) {
    lines.push(
      change.new_agents_included
        ? t("Access to future agents was restored.")
        : t("Agents added later would be hidden."),
    );
  }
  if (change.device_limit && change.new_agents_included == null) {
    lines.push(
      change.device_limit === "set"
        ? t("This change set limits that apply even if a role allows more.")
        : t("The owner removed this device’s extra limits."),
    );
  }
  if (!change.levels.length) lines.push(t("Access to existing agents stayed the same."));
  return lines;
}

function History({ close }: { close: () => void }) {
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const history = useQuery<AccessChange[], EngineError>({
    ...opQuery(useEngine(), useWorkspace().id, "devices.history", {}),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const kinds = historyKinds();
  const term = search.trim().toLocaleLowerCase();
  return (
    <Dialog open onOpenChange={(open) => !open && close()} title={t("Access history")} width="lg">
      <p className="text-fg2">{t("The latest 500 changes on this server, newest first.")}</p>
      <div className="my-3 flex flex-wrap gap-2">
        <Input
          className="min-w-44 flex-1"
          type="search"
          aria-label={t("Search access history")}
          placeholder={t("Search devices, workspaces and agents")}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Select
          value={filter}
          label={t("Type of change")}
          onChange={setFilter}
          options={[
            { value: "all", label: t("All changes") },
            ...Array.from(kinds, ([value, label]) => ({ value, label })),
          ]}
        />
      </div>
      <Load query={history}>
        {(changes) => <HistoryEntries changes={changes} kinds={kinds} filter={filter} term={term} />}
      </Load>
    </Dialog>
  );
}

export function historyKinds() {
  return new Map([
    ["admin_granted", t("Team admin access granted")],
    ["admin_ended", t("Team admin access ended")],
    ["joined", t("Device joined")],
    ["role", t("Role changed")],
    ["workspaces", t("Workspace access changed")],
    ["agents", t("Agent access changed")],
    ["confirmed", t("Team member confirmed")],
    ["left", t("Signed out")],
    ["left_server", t("Left server")],
    ["removed", t("Access removed")],
    ["chrome", t("Chrome access ended")],
    ["directory_added", t("Directory connected")],
    ["directory_removed", t("Directory disconnected")],
    ["directory_rotated", t("Directory token replaced")],
    ["directory_invited", t("Directory pairing code issued")],
    ["directory_active", t("Directory member enabled")],
    ["directory_inactive", t("Directory member disabled")],
    ["directory_deleted", t("Directory member deleted")],
    ["directory_revoked", t("Directory device signed out")],
  ]);
}

export function HistoryEntries({
  changes,
  kinds,
  filter,
  term,
}: {
  changes: AccessChange[];
  kinds: Map<string, string>;
  filter: string;
  term: string;
}) {
  const rows = changes.flatMap((item) => {
    const label = kinds.get(item.kind);
    if (!label || (filter !== "all" && item.kind !== filter)) return [];
    const agents = item.kind === "agents";
    const change = agents && item.granted?.agent_changes;
    const title =
      change && !change.levels.length && change.new_agents_included == null
        ? t("Device limits changed")
        : label;
    const details = agents ? agentDetails(item) : [];
    const scopes = scopesFor(item);
    const by =
      item.changed_by ??
      ([
        "admin_ended",
        "joined",
        "left_server",
        "chrome",
        "directory_active",
        "directory_inactive",
        "directory_deleted",
        "directory_revoked",
      ].includes(item.kind)
        ? null
        : t("Server owner"));
    if (![title, item.device, by, scopes, ...details].some((v) => v?.toLocaleLowerCase().includes(term)))
      return [];
    return [
      <li key={item.seq} className="space-y-1 py-3 wrap-anywhere">
        <div className="flex flex-wrap items-baseline justify-between gap-1">
          <strong>
            {item.device} · {title}
          </strong>
          <Time at={item.at} clock className="text-sm text-mute" />
        </div>
        {scopes && <p className="text-sm text-fg2">{scopes}</p>}
        {details.map((line, index) => (
          <p className="text-sm" key={index}>
            {line}
          </p>
        ))}
        {by && <p className="text-sm text-mute">{t("Changed by {name}", { name: by })}</p>}
      </li>,
    ];
  });
  return rows.length ? (
    <ol className="divide-y divide-line">{rows}</ol>
  ) : (
    <p role="status">
      {changes.length ? t("No changes match this search.") : t("No changes to access yet.")}
    </p>
  );
}
