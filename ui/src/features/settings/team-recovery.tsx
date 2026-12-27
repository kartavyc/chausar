import type { Device, DeviceTeam, PendingPairing, Workspace } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Field, List, Row, Section, Select, useNow } from "@/kit";
import { type Rooms, sameAccess } from "./team-setup";

export function UnusedCodes({ pending, workspaces }: { pending: PendingPairing[]; workspaces: Workspace[] }) {
  const now = useNow(true);
  const cancel = useAction("devices.pair_cancel");
  const active = pending.filter((p) => p.expires_at > now);
  if (!active.length) return null;
  return (
    <Section title={t("Unused codes")}>
      <p className="mb-2 text-sm text-fg2">
        {t("Codes can only be seen when created. Cancel one here to stop it working.")}
      </p>
      <List aria-label={t("Unused codes")}>
        {active.map((p) => {
          const scope = p.workspaces
            ?.map((id) => workspaces.find((w) => w.id === id)?.name ?? t("Unknown workspace"))
            .join(", ");
          const role = p.role === "owner" ? t("Owner") : p.role === "member" ? t("Member") : t("Viewer");
          return (
            <Row
              key={p.id}
              title={p.name || t("New device")}
              sub={
                <span className={!scope ? "font-medium text-fail" : undefined}>
                  {role} · {scope || t("Every workspace")}
                </span>
              }
              stack
              showActions
              meta={t("Expires in {n}s", { n: Math.ceil((p.expires_at - now) / 1000) })}
              actions={
                <Button
                  size="sm"
                  busy={cancel.isPending && cancel.variables?.id === p.id}
                  onClick={() => cancel.mutate({ id: p.id })}
                >
                  {t("Cancel code")}
                </Button>
              }
            />
          );
        })}
      </List>
    </Section>
  );
}

export function savedRooms(team: DeviceTeam, workspaces: Workspace[]): Rooms {
  const room = (id: string) => workspaces.find((w) => w.id === id && w.state === "active");
  return { shared: room(team.shared_id), first: room(team.first_id), second: room(team.second_id) };
}

export function SavedTeams({
  teams,
  workspaces,
  pending,
  devices,
  resume,
}: {
  teams: DeviceTeam[];
  workspaces: Workspace[];
  pending: PendingPairing[];
  devices: Device[];
  resume: (team: DeviceTeam) => void;
}) {
  const now = useNow(true);
  if (!teams.length) return null;
  return (
    <List aria-label={t("Saved teams")} className="mt-3">
      {teams.map((team) => {
        const rooms = savedRooms(team, workspaces);
        const missing = !rooms.shared || !rooms.first || !rooms.second;
        const joined = (name: string, id: string) =>
          devices.some(
            (d) =>
              d.role === "member" &&
              !d.revoked_at &&
              (d.team_room ? d.team_room === id : d.name === name) &&
              sameAccess(d.workspaces, team.shared_id, id),
          );
        const waiting = pending.some(
          (p) =>
            p.expires_at > now &&
            (!p.workspaces || p.workspaces.includes(team.first_id) || p.workspaces.includes(team.second_id)),
        );
        const both = joined(team.first_name, team.first_id) && joined(team.second_name, team.second_id);
        return (
          <Row
            key={team.id}
            title={rooms.shared?.name ?? t("Workspace unavailable")}
            sub={team.first_name + " · " + team.second_name}
            showActions
            stack
            meta={
              missing
                ? t("Restore the workspace first")
                : both
                  ? t("Both connected")
                  : waiting
                    ? t("Cancel unused codes first")
                    : null
            }
            actions={
              !missing &&
              !waiting && (
                <Button size="sm" onClick={() => resume(team)}>
                  {both ? t("Check team chats") : t("Resume setup")}
                </Button>
              )
            }
          />
        );
      })}
    </List>
  );
}

export function SelectRooms({
  choices,
  rooms,
  change,
  first,
  second,
  confirmed,
  onConfirm,
}: {
  choices: Workspace[];
  rooms: Rooms;
  change: (rooms: Rooms) => void;
  first: string;
  second: string;
  confirmed: boolean;
  onConfirm: (v: boolean) => void;
}) {
  function pick(key: keyof Rooms, label: string) {
    const kind = key === "shared" ? "business" : "personal";
    return (
      <Field label={label}>
        <Select
          value={rooms[key]?.id ?? "new"}
          options={[
            { label: t("Create new"), value: "new" },
            ...choices
              .filter((w) => w.kind === kind && w.state === "active")
              .map((w) => ({ label: w.name, value: w.id })),
          ]}
          onChange={(id) => change({ ...rooms, [key]: choices.find((w) => w.id === id) })}
        />
      </Field>
    );
  }
  return (
    <div className="space-y-3 rounded-lg border border-line p-3">
      <p className="text-sm text-fg2">
        {t(
          "Choose only spaces from a previous setup. A selected space includes all its existing chats, dashboards and files.",
        )}
      </p>
      {pick("shared", t("Shared with both people"))}
      {pick("first", t("Personal space for {name}", { name: first.trim() || t("First person") }))}
      {pick("second", t("Personal space for {name}", { name: second.trim() || t("Second person") }))}
      {rooms.first && rooms.first.id === rooms.second?.id && (
        <p role="alert" className="text-fail">
          {t("Choose a different personal workspace for each member.")}
        </p>
      )}
      <Checkbox
        label={t("I checked who will see the existing work in these spaces.")}
        checked={confirmed}
        onChange={onConfirm}
      />
    </div>
  );
}
