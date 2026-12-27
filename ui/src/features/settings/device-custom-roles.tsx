import { useState } from "react";
import type { Agent, AgentLevel, Device, Workspace } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace, WorkspaceScope } from "@/engine";
import type { Input, Output } from "@/engine/ops";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  Input as TextInput,
  List,
  Load,
  Row,
  Section,
  Select,
} from "@/kit";
import { agentLevelOptions } from "./device-agents";

type DeviceCustomRole = Output<"devices.custom_roles">["roles"][number];
type CustomRoleLevels = DeviceCustomRole["agents"];

export function DeviceCustomRoles({ devices }: { devices: Device[] }) {
  const supported = useHasAll([
    "devices.custom_roles",
    "devices.save_custom_role",
    "devices.apply_custom_role",
  ]);
  const here = useWorkspace();
  const [selected, select] = useState<string>();
  const workspaces = useOp("workspaces.list", {}, { enabled: supported }).data ?? [];
  const rooms = workspaces.filter((room) => room.state === "active");
  const room = rooms.find((room) => room.id === (selected ?? here.id)) ?? rooms[0];
  if (!supported || !room) return null;
  return (
    <Section title={t("Custom roles")}>
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {t(
            "Set agent access for linked members in one workspace. Each device keeps its own access limits.",
          )}
        </p>
        <Field label={t("Role workspace")}>
          <Select
            value={room.id}
            onChange={select}
            disabled={rooms.length < 2}
            options={rooms.map((room) => ({ value: room.id, label: workspaceName(room, workspaces) }))}
          />
        </Field>
        <WorkspaceScope workspace={room}>
          <WorkspaceRoles key={room.id} room={room} devices={devices} />
        </WorkspaceScope>
      </div>
    </Section>
  );
}

type RoleSet = Output<"devices.custom_roles">;
type Editing = { role?: DeviceCustomRole } | { device: Device };

function WorkspaceRoles({ room, devices }: { room: Workspace; devices: Device[] }) {
  const roles = useOp("devices.custom_roles", { workspace_id: room.id });
  const agents = useOp("agents.list", { include_archived: true });
  const [editing, setEditing] = useState<Editing>();
  const close = () => {
    setEditing(undefined);
    void roles.refetch();
  };
  const data = roles.data;
  const roster = devices.filter((device) => !device.revoked_at && device.role !== "owner");
  const eligible = roster.filter(
    (device) =>
      !device.directory_managed &&
      device.platform !== "Chrome panel" &&
      (device.workspaces?.includes(room.id) ?? true) &&
      (device.role === "member" || !!data?.assignments[device.id]),
  );
  // Assigning a device advances both role revisions. Don't let a fresh
  // editor capture the preceding revision while the roster is refreshing.
  const ready = roles.isSuccess && !roles.isFetching && agents.isSuccess;
  return (
    <>
      {agents.error && <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />}
      <Load query={roles}>
        {({ roles, assignments }) => (
          <>
            {roles.length === 0 && (
              <p className="text-sm text-fg2">{t("No custom roles in this workspace.")}</p>
            )}
            <Button disabled={!ready} onClick={() => setEditing({})}>
              {t("Create custom role")}
            </Button>
            {!!roles.length && (
              <List aria-label={t("Custom roles")}>
                {roles.map((role) => (
                  <Row
                    key={role.id}
                    title={role.name}
                    showActions
                    actions={
                      <Button size="sm" disabled={!ready} onClick={() => setEditing({ role })}>
                        {t("Edit role {name}", { name: role.name })}
                      </Button>
                    }
                  />
                ))}
              </List>
            )}
            {!!eligible.length && (
              <List aria-label={t("Linked member devices")}>
                {eligible.map((device) => {
                  const assigned = roles.find((role) => role.id === assignments[device.id]);
                  return (
                    <Row
                      key={device.id}
                      title={device.name}
                      sub={
                        assigned?.name ??
                        (Object.hasOwn(assignments, device.id) ? t("Role revoked") : t("No custom role"))
                      }
                      showActions
                      actions={
                        <Button
                          size="sm"
                          disabled={!ready || (device.role === "member" ? !roles.length : !assigned)}
                          onClick={() => setEditing({ device })}
                        >
                          {t("Change custom role for {name}", { name: device.name })}
                        </Button>
                      }
                    />
                  );
                })}
              </List>
            )}
          </>
        )}
      </Load>
      {editing &&
        data &&
        agents.data &&
        ("device" in editing ? (
          <AssignRole room={room} device={editing.device} data={data} agents={agents.data} close={close} />
        ) : (
          <EditRole
            room={room}
            role={editing.role}
            agents={agents.data}
            members={
              editing.role ? roster.filter((device) => data.assignments[device.id] === editing.role?.id) : []
            }
            close={close}
          />
        ))}
    </>
  );
}

function EditRole({
  room,
  role,
  agents,
  members,
  close,
}: {
  room: Workspace;
  role?: DeviceCustomRole;
  agents: Agent[];
  members: Device[];
  close: () => void;
}) {
  const [name, setName] = useState(role?.name ?? "");
  const [levels, setLevels] = useState<CustomRoleLevels>(role?.agents ?? {});
  const [review, setReview] = useState<{ input: Input<"devices.save_custom_role">; members: string[] }>();
  const save = useAction("devices.save_custom_role", { onSuccess: close, quiet: true });
  const options = agentLevelOptions(true);
  return (
    <Dialog
      open
      title={review ? t("Review custom role") : role ? t("Edit custom role") : t("Create custom role")}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        review ? (
          <>
            <Button
              disabled={save.isPending}
              onClick={() => {
                save.reset();
                setReview(undefined);
              }}
            >
              {t("Back")}
            </Button>
            <Button kind="primary" busy={save.isPending} onClick={() => save.mutate(review.input)}>
              {t("Save custom role")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            disabled={!name.trim()}
            onClick={() =>
              setReview({
                input: {
                  workspace_id: room.id,
                  review: roleRef(role),
                  name: name.trim(),
                  agents: Object.fromEntries(
                    agents.flatMap(({ id }) =>
                      levels[id] && levels[id] !== "none" ? [[id, levels[id]]] : [],
                    ),
                  ),
                },
                members: members.map((device) => device.name),
              })
            }
          >
            {t("Review role")}
          </Button>
        )
      }
    >
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {t("Workspace")} · {room.name}
        </p>
        {review ? (
          <>
            <p className="font-semibold">{review.input.name}</p>
            <ScopeReview agents={agents} levels={review.input.agents} />
            {review.members.length ? (
              <div>
                <p>{t("Devices using this role will receive the new limits.")}</p>
                <ul className="list-inside list-disc text-sm">
                  {review.members.map((member, index) => (
                    <li key={index}>{member}</li>
                  ))}
                </ul>
              </div>
            ) : (
              <p className="text-sm text-fg2">{t("You can assign this role after saving it.")}</p>
            )}
          </>
        ) : (
          <>
            <Field label={t("Role name")}>
              <TextInput autoFocus value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
            </Field>
            {agents.map((agent) => (
              <Field key={agent.id} label={agent.name}>
                <Select
                  value={levels[agent.id] ?? "none"}
                  onChange={(level) => setLevels((before) => ({ ...before, [agent.id]: level }))}
                  options={options}
                />
              </Field>
            ))}
            {agents.length === 0 && <p>{t("There are no agents in this workspace.")}</p>}
          </>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

const depth: Record<AgentLevel, number> = { none: 0, view: 1, chat: 2, manage: 3 };

function effective(role: DeviceCustomRole, device: Device, ws: string): CustomRoleLevels {
  const cap = device.agents?.[ws];
  return Object.fromEntries(
    Object.entries(role.agents).flatMap(([id, level]) => {
      const allowed = cap ? (cap[id] ?? "none") : "manage";
      const result = depth[level] <= depth[allowed] ? level : allowed;
      return result === "none" ? [] : [[id, result]];
    }),
  );
}

function roleRef(role?: DeviceCustomRole) {
  return role ? { id: role.id, revision: role.revision } : null;
}

function AssignRole({
  room,
  device,
  data,
  agents,
  close,
}: {
  room: Workspace;
  device: Device;
  data: RoleSet;
  agents: Agent[];
  close: () => void;
}) {
  const [choice, setChoice] = useState("");
  const [review, setReview] = useState<{ name?: string; input: Input<"devices.apply_custom_role"> }>();
  const save = useAction("devices.apply_custom_role", { onSuccess: close, quiet: true });
  const prior = data.roles.find((role) => role.id === data.assignments[device.id]);
  const chosen = data.roles.find((role) => role.id === choice);
  const options =
    device.role === "member"
      ? data.roles
          .filter((role) => role.id !== prior?.id)
          .map((role) => ({ value: role.id, label: role.name }))
      : [];
  if (prior) options.push({ value: "revoke", label: t("Revoke custom role") });
  return (
    <Dialog
      open
      title={review ? t("Review role change") : t("Change custom role for {name}", { name: device.name })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        review ? (
          <>
            <Button
              disabled={save.isPending}
              onClick={() => {
                save.reset();
                setReview(undefined);
              }}
            >
              {t("Back")}
            </Button>
            <Button
              kind={review.input.role ? "primary" : "danger"}
              busy={save.isPending}
              onClick={() => save.mutate(review.input)}
            >
              {review.input.role ? t("Apply custom role") : t("Revoke custom role")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            disabled={!choice}
            onClick={() =>
              setReview({
                name: chosen?.name,
                input: {
                  workspace_id: room.id,
                  device_id: device.id,
                  prior: roleRef(prior),
                  role: roleRef(chosen),
                  reviewed_agents: chosen ? effective(chosen, device, room.id) : {},
                },
              })
            }
          >
            {t("Review role change")}
          </Button>
        )
      }
    >
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {t("Workspace")} · {room.name}
        </p>
        {review ? (
          <>
            <p className="font-semibold">
              {device.name} · {review.name ?? t("Revoke custom role")}
            </p>
            <ScopeReview agents={agents} levels={review.input.reviewed_agents} />
            <p className="text-sm text-fg2">{t("This device reconnects with the access you save.")}</p>
          </>
        ) : (
          <Field label={t("Custom role")}>
            <Select
              value={choice}
              onChange={setChoice}
              placeholder={t("Choose a custom role")}
              options={options}
            />
          </Field>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

function ScopeReview({ agents, levels }: { agents: Agent[]; levels: CustomRoleLevels }) {
  const options = agentLevelOptions(true);
  const visible = agents.filter(({ id }) => levels[id] && levels[id] !== "none");
  return visible.length ? (
    <>
      <ul className="list-inside list-disc text-sm">
        {visible.map(({ id, name }) => (
          <li key={id}>
            {name} · {options.find((option) => option.value === levels[id])?.label}
          </li>
        ))}
      </ul>
      <p className="text-sm text-fg2">{t("All other agents stay hidden, including new agents.")}</p>
    </>
  ) : (
    <p>{t("Agent access in this workspace will be closed.")}</p>
  );
}
