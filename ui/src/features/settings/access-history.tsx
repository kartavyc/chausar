import { useEffect, useRef, useState } from "react";
import type { AccessChange, AccessScope, AgentLevelChange, Device } from "@/contracts";
import { useCall, useEngine, useHas, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Input, Select, Waiting } from "@/kit";
import { full } from "@/kit/format";
import { useOwner } from "@/shell/role";
import { agentLevelOptions } from "./device-agents";
import { SettingTarget } from "./target";

type DeviceList = { devices?: Device[] };

export function AccessHistory({ devices }: DeviceList) {
  const available = useHas("devices.history");
  const owner = useOwner();
  const workspace = useWorkspace();
  return available && owner ? <OwnerHistory key={workspace.id} devices={devices} /> : null;
}

function OwnerHistory({ devices }: DeviceList) {
  const [open, show] = useState(false);
  const returnTo = useRef<HTMLElement | null>(null);
  const review = (device: Device) => {
    // Only the exact pairing may receive focus, even after a rename.
    returnTo.current = document.getElementById("paired-" + device.history_ref);
    show(false);
  };
  return (
    <>
      <SettingTarget name="access-history">
        <Button
          onClick={() => {
            returnTo.current = null;
            show(true);
          }}
        >
          {t("Access history")}
        </Button>
      </SettingTarget>
      {open && (
        <Dialog open returnTo={returnTo} onOpenChange={show} title={t("Access history")} width="lg">
          <p className="text-fg2">{t("The latest 500 changes on this server, newest first.")}</p>
          <HistoryFeed devices={devices} review={review} />
        </Dialog>
      )}
    </>
  );
}

function roleName(role: AccessScope["role"]) {
  return role === "owner" ? t("Owner") : role === "member" ? t("Member") : t("Viewer");
}

function describe(scope: AccessScope) {
  const rooms = scope.rooms ? scope.rooms.join(", ") || t("No workspace access") : t("Every workspace");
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

function levelDetails(levels: AgentLevelChange[]) {
  const labels = new Map(agentLevelOptions(true).map(({ value, label }) => [value, label]));
  return levels.map(({ name, before, after }) =>
    t("{name} · {after} (previously {before})", {
      name,
      before: labels.get(before) ?? "",
      after: labels.get(after) ?? "",
    }),
  );
}

function deviceChange(item: AccessChange) {
  if (item.kind === "history_granted")
    return t("This device could read team history without changing access.");
  if (item.kind === "history_ended") return t("This device lost permission to read team history.");
  if (item.kind !== "role" || !item.granted) return;
  switch (item.granted.role) {
    case "viewer":
      return t("This device could only read chats for agents it could see.");
    case "member":
      return t("This device could work with agents within its assigned limits.");
    case "owner":
      return t("This device gained full control of the server and all workspaces.");
  }
}

function agentDetails(item: AccessChange) {
  if (item.kind !== "agents") {
    return (
      item.granted?.workspace_levels?.flatMap(({ workspace, levels }) =>
        levelDetails(levels).map((line) => [workspace, line].join(" · ")),
      ) ?? []
    );
  }
  const change = item.granted?.agent_changes;
  if (!change) return [t("The workspace and individual agent permissions weren’t recorded.")];
  const lines = levelDetails(change.levels);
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
  const before = item.prior?.custom_roles;
  const after = item.granted?.custom_roles;
  if (before && after) {
    const same = before.length === after.length && before.every((name, i) => after[i] === name);
    lines.unshift(
      same
        ? [t("Custom roles"), after.join(", ") || t("No custom role")].join(" · ")
        : t("Custom roles · {before} → {after}", {
            before: before.join(", ") || t("No custom role"),
            after: after.join(", ") || t("No custom role"),
          }),
    );
  }
  if (!change.levels.length) lines.push(t("Access to existing agents stayed the same."));
  return lines;
}

type Actions = DeviceList & { review?: (device: Device) => void };

// A reconnect can follow a role change. Never display the previous connection's rows.
export function HistoryFeed(props: Actions & { team?: boolean }) {
  return useStatus().state === "online" ? <ConnectedHistory {...props} /> : <Waiting />;
}

function ConnectedHistory({ team = false, ...actions }: Actions & { team?: boolean }) {
  const call = useCall();
  const engine = useEngine();
  const [changes, setChanges] = useState<AccessChange[] | null>();
  const [attempt, retry] = useState(0);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const [deviceRef, choose] = useState<string>();
  const selected = deviceRef && changes?.find((item) => item.identity?.device_ref === deviceRef);
  // Never reuse private rows between openings. A device event can arrive
  // during the very first read, before there is a query result to invalidate.
  useEffect(() => {
    let pending: AbortController | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const load = () => {
      pending?.abort();
      const request = new AbortController();
      pending = request;
      void call(team ? "team_access.history" : "devices.history", {}, request.signal)
        .then((rows) => {
          if (!request.signal.aborted) setChanges(rows);
        })
        .catch(() => {
          if (!request.signal.aborted) {
            setChanges(null);
            choose(undefined);
          }
        });
    };
    const off = engine.onEvent((event) => {
      if (team && (event.topic === "holds" || event.topic === "workspaces")) {
        // The team and both rooms have to stay active throughout delegation.
        setChanges(undefined);
        choose(undefined);
      } else if (event.topic !== "devices") return;
      pending?.abort();
      // One team edit can announce several devices in a single transaction.
      timer ??= setTimeout(() => {
        timer = undefined;
        load();
      }, 40);
    });
    const reset = engine.onReset(() => {
      setChanges(undefined);
      choose(undefined);
      load();
    });
    load();
    return () => {
      pending?.abort();
      clearTimeout(timer);
      off();
      reset();
    };
  }, [call, engine, team, attempt]);
  const kinds = historyKinds();
  const term = search.trim().toLocaleLowerCase();
  const only = (entry?: AccessChange) => {
    choose(entry?.identity?.device_ref);
    setSearch("");
    setFilter("all");
  };
  if (changes === null)
    return (
      <div role="alert">
        <p>{t("Could not confirm access to this history.")}</p>
        <Button onClick={() => retry((n) => n + 1)}>{t("Try again")}</Button>
      </div>
    );
  const options = Array.from(kinds, ([value, label]) => ({ value, label })).filter(
    ({ value }) =>
      !team || (value !== "custom_roles" && value !== "chrome" && !value.startsWith("directory_")),
  );
  return (
    <>
      <div className="my-3 flex flex-wrap gap-2">
        <Input
          className="min-w-44 flex-1"
          type="search"
          aria-label={t("Search access history")}
          placeholder={t("Search people, devices, roles and agents")}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Select
          value={filter}
          label={t("Type of change")}
          onChange={setFilter}
          options={[{ value: "all", label: t("All changes") }, ...options]}
        />
      </div>
      {deviceRef && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          {selected && <strong className="wrap-anywhere">{deviceLabel(selected, team)}</strong>}
          <Button size="sm" onClick={() => only()}>
            {t("Show all devices")}
          </Button>
        </div>
      )}
      {changes ? (
        <HistoryEntries
          key={JSON.stringify([term, filter, deviceRef])}
          {...actions}
          changes={changes}
          kinds={kinds}
          filter={filter}
          term={term}
          team={team}
          deviceRef={deviceRef}
          only={only}
        />
      ) : (
        <Waiting />
      )}
    </>
  );
}

function deviceLabel(item: AccessChange, team: boolean) {
  // Shared rows already have the same short device label as the team review.
  if (team) return item.device;
  const member = item.identity?.member;
  return [member !== item.device && member, item.device, item.identity?.device_ref.slice(0, 6)]
    .filter(Boolean)
    .join(" · ");
}

export function historyKinds() {
  return new Map([
    ["history_granted", t("Team history reading allowed")],
    ["history_ended", t("Team history reading ended")],
    ["admin_granted", t("Team admin access granted")],
    ["admin_ended", t("Team admin access ended")],
    ["joined", t("Device joined")],
    ["role", t("Role changed")],
    ["custom_roles", t("Custom roles changed")],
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

function changedBy(item: AccessChange) {
  if (item.changed_by) {
    const person = item.identity?.actor_member;
    return [person !== item.changed_by && person, item.changed_by, item.identity?.actor_ref?.slice(0, 6)]
      .filter(Boolean)
      .join(" · ");
  }
  // An invitation, directory sync, or automatic withdrawal can have no actor.
  // For old agent changes the record may not identify who applied the limit.
  if (item.kind === "agents" && item.identity) return t("Server owner");
  if (
    [
      "role",
      "workspaces",
      "confirmed",
      "removed",
      "admin_granted",
      "history_granted",
      "directory_added",
      "directory_removed",
      "directory_rotated",
      "directory_invited",
    ].includes(item.kind)
  ) {
    return t("Server owner");
  }
  return null;
}

export function HistoryEntries({
  changes,
  kinds,
  filter,
  term,
  deviceRef,
  team = false,
  only,
  devices,
  review,
}: Actions & {
  team?: boolean;
  deviceRef?: string;
  only?: (entry: AccessChange) => void;
  changes: AccessChange[];
  kinds: Map<string, string>;
  filter: string;
  term: string;
}) {
  const [anchor, setAnchor] = useState<number>();
  const paired = new Map(devices?.map((d) => [d.history_ref, d]));
  const rows = changes.flatMap((item) => {
    const ref = item.identity?.device_ref;
    if (deviceRef && deviceRef !== ref) return [];
    const custom = !!item.granted?.custom_roles;
    const label =
      team && item.kind === "workspaces"
        ? item.granted
          ? t("Shared workspace access granted")
          : t("Shared workspace access removed")
        : kinds.get(custom ? "custom_roles" : item.kind);
    if (
      filter !== "all" &&
      item.kind !== filter &&
      !(custom && filter === "custom_roles") &&
      !(filter === "agents" && item.granted?.workspace_levels?.length)
    )
      return [];
    const agents = item.kind === "agents";
    const change = agents && item.granted?.agent_changes;
    const title =
      !custom && change && !change.levels.length && change.new_agents_included == null
        ? t("Device limits changed")
        : (label ?? t("Access changed"));
    const details = agentDetails(item);
    const explanation = deviceChange(item);
    if (explanation) details.unshift(explanation);
    const scopes = scopesFor(item);
    const by = changedBy(item);
    const subject = deviceLabel(item, team);
    const current = ref ? paired.get(ref) : undefined;
    const today =
      current && current.revoked_at == null
        ? t("Now · {name} · {role}", { name: current.name, role: roleName(current.role) })
        : null;
    if (![title, subject, by, scopes, ...details].some((v) => v?.toLocaleLowerCase().includes(term)))
      return [];
    return [{ item, ref, title, subject, scopes, details, by, today, current }];
  });
  if (!rows.length)
    return (
      <p role="status">
        {changes.length ? t("No changes match this search.") : t("No changes to access yet.")}
      </p>
    );

  // Both logs arrive in sequence order. Keep the first visible sequence stable
  // as new rows arrive, even when a whole batch has the same clock time.
  const size = 25;
  const start = Math.max(
    0,
    rows.findIndex(({ item }) => item.seq === anchor),
  );
  const end = Math.min(start + size, rows.length);
  return (
    <>
      {rows.length > size && (
        <div className="my-2 flex flex-wrap items-center gap-2">
          <p role="status" className="text-sm text-fg2">
            {t("Changes {first} to {last} of {total}", { first: start + 1, last: end, total: rows.length })}
          </p>
          <Button
            size="sm"
            aria-disabled={!start}
            onClick={() => {
              if (start) setAnchor(start <= size ? undefined : rows[start - size]?.item.seq);
            }}
          >
            {t("Newer changes")}
          </Button>
          <Button
            size="sm"
            aria-disabled={end === rows.length}
            onClick={() => end < rows.length && setAnchor(rows[end]?.item.seq)}
          >
            {t("Older changes")}
          </Button>
        </div>
      )}
      <ol className="divide-y divide-line" start={start + 1}>
        {rows.slice(start, end).map(({ item, ref, title, subject, scopes, details, by, today, current }) => (
          <li key={item.seq} className="space-y-1 py-3 wrap-anywhere">
            <div className="flex flex-wrap items-baseline justify-between gap-1">
              <strong>
                <bdi>{subject}</bdi> · {title}
              </strong>
              <time className="text-sm text-mute">{full(item.at)}</time>
            </div>
            {scopes && <p className="text-sm text-fg2">{scopes}</p>}
            {details.map((line, index) => (
              <p className="text-sm" key={index}>
                {line}
              </p>
            ))}
            {by && <p className="text-sm text-mute">{t("Changed by {name}", { name: by })}</p>}
            {ref && only && (!deviceRef || devices) && (
              <details className="text-sm">
                <summary className="cursor-pointer text-fg2">{t("Device details")}</summary>
                {today && <p className="mt-1">{today}</p>}
                {devices && (!current || current.revoked_at != null) && (
                  <p>{t("This device is no longer paired.")}</p>
                )}
                <div className="mt-2 flex flex-wrap gap-2">
                  {!deviceRef && (
                    <Button size="sm" onClick={() => only(item)}>
                      {t("Only this device")}
                    </Button>
                  )}
                  {review && current && current.revoked_at == null && (
                    <Button size="sm" onClick={() => review(current)}>
                      {t("Find this device")}
                    </Button>
                  )}
                </div>
              </details>
            )}
          </li>
        ))}
      </ol>
    </>
  );
}
