import { useState } from "react";
import type { Agent, Device, Workspace } from "@/contracts";
import {
  useAction,
  useHasAll,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
  WorkspaceScope,
} from "@/engine";
import type { Input } from "@/engine/ops";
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
import { AssignRoleSet } from "./device-custom-role-assignment";
import {
  assignedRoleIds,
  canAssignRoles,
  type DeviceCustomRole,
  type RoleLevels,
  type RoleSet,
  roleRef,
  rolesById,
  sameAssignmentTarget,
} from "./device-custom-role-levels";
import { AssignLegacyRole } from "./device-custom-role-legacy";
import { useRoleAction } from "./device-custom-role-operations";
import { RemoveRole } from "./device-custom-role-removal";
import { RoleReviewIssue, ScopeReview } from "./device-custom-role-review";
import { SettingTarget } from "./target";

export function DeviceCustomRoles({ devices }: { devices: Device[] }) {
  const supported = useHasAll([
    "devices.custom_roles",
    "devices.save_custom_role",
    "devices.apply_custom_role",
  ]);
  const ops = useOperations().data;
  const deviceList = useOp("devices.list", {}, { enabled: supported });
  const here = useWorkspace();
  const [selected, select] = useState<string>();
  const workspaces = useOp("workspaces.list", {}, { enabled: supported }).data ?? [];
  const rooms = workspaces.filter((room) => room.state === "active");
  const room = rooms.find((room) => room.id === (selected ?? here.id)) ?? rooms[0];
  if (!supported || !room) return null;
  return (
    <SettingTarget name="custom-roles" className="mb-10 last:mb-0">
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
            <WorkspaceRoles
              key={room.id}
              room={room}
              devices={deviceList.data ?? devices}
              devicesReady={deviceList.isSuccess && !deviceList.isFetching}
              refreshDevices={() => void deviceList.refetch()}
              supportsSets={ops?.has("devices.apply_custom_roles") ?? false}
              supportsRemoval={
                (ops?.has("devices.preview_remove_custom_role") && ops.has("devices.remove_custom_role")) ??
                false
              }
            />
          </WorkspaceScope>
        </div>
      </Section>
    </SettingTarget>
  );
}

type Editing =
  | { kind: "edit"; role?: DeviceCustomRole }
  | { kind: "assign"; device: Device }
  | { kind: "remove"; role: DeviceCustomRole; data: RoleSet; devices: Device[]; agents: Agent[] };

const rowLayout =
  "[&>div:first-child>div:last-child]:max-w-[65%] narrow:[&>div:first-child]:flex-col narrow:[&>div:first-child]:items-start narrow:[&>div:first-child>div:last-child]:max-w-full";
const rowButton = "h-auto min-h-7 max-w-full py-1 text-start whitespace-normal wrap-anywhere";

function WorkspaceRoles({
  room,
  devices,
  devicesReady,
  refreshDevices,
  supportsSets,
  supportsRemoval,
}: {
  room: Workspace;
  devices: Device[];
  devicesReady: boolean;
  refreshDevices: () => void;
  supportsSets: boolean;
  supportsRemoval: boolean;
}) {
  const roles = useOp("devices.custom_roles", { workspace_id: room.id }, { topics: ["agents"] });
  const agents = useOp("agents.list", { include_archived: true });
  const status = useStatus();
  const [editing, setEditing] = useState<Editing>();
  const close = () => setEditing(undefined);
  const afterSave = () => {
    close();
    void roles.refetch();
  };
  const refresh = () => {
    afterSave();
    refreshDevices();
    void agents.refetch();
  };
  const preview = useRoleAction("devices.preview_remove_custom_role", { quiet: true });
  const data: RoleSet | undefined = roles.data;
  const roster = devices.filter((device) => device.revoked_at == null && device.role !== "owner");
  const eligible = roster.filter(
    (device) =>
      canAssignRoles(device, room.id) &&
      (device.role === "member" ||
        (data &&
          (supportsSets ? assignedRoleIds(data, device.id) !== undefined : !!data.assignments[device.id]))),
  );
  // Assigning a device advances both role revisions. Don't let a fresh
  // editor capture the preceding revision while the roster is refreshing.
  const ready =
    status.state === "online" &&
    devicesReady &&
    roles.isSuccess &&
    !roles.isFetching &&
    agents.isSuccess &&
    !agents.isFetching;
  const currentDevice =
    editing?.kind === "assign" ? devices.find(({ id }) => id === editing.device.id) : undefined;
  return (
    <>
      {agents.error && <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />}
      {roles.data && roles.error && <ErrorNote error={roles.error} onRetry={() => void roles.refetch()} />}
      <Load query={roles}>
        {({ roles }) => (
          <>
            {roles.length === 0 && (
              <p className="text-sm text-fg2">{t("No custom roles in this workspace.")}</p>
            )}
            <Button disabled={!ready} onClick={() => setEditing({ kind: "edit" })}>
              {t("Create custom role")}
            </Button>
            {!!roles.length && (
              <List aria-label={t("Custom roles")}>
                {roles.map((role) => (
                  <Row
                    key={role.id}
                    title={role.name}
                    stack
                    className={rowLayout}
                    showActions
                    actions={
                      <div className="flex min-w-0 flex-wrap gap-2">
                        <Button
                          size="sm"
                          className={rowButton}
                          disabled={!ready}
                          onClick={() => setEditing({ kind: "edit", role })}
                        >
                          {t("Edit role {name}", { name: role.name })}
                        </Button>
                        {supportsRemoval && (
                          <Button
                            size="sm"
                            className={rowButton}
                            disabled={!ready}
                            onClick={() => {
                              if (!data || !agents.data) return;
                              preview.reset();
                              setEditing({ kind: "remove", role, data, devices, agents: agents.data });
                              preview.mutate({ workspace_id: room.id, review: roleRef(role) });
                            }}
                          >
                            {t("Review removal of {name}", { name: role.name })}
                          </Button>
                        )}
                      </div>
                    }
                  />
                ))}
              </List>
            )}
            {!!eligible.length && (
              <List aria-label={t("Linked member devices")}>
                {eligible.map((device) => {
                  const ids = data && assignedRoleIds(data, device.id);
                  const assigned = rolesById(roles, ids ?? []);
                  const missing = assigned.length !== (ids?.length ?? 0);
                  return (
                    <Row
                      key={device.id}
                      title={device.name}
                      stack
                      className={rowLayout}
                      sub={
                        <span className="whitespace-normal wrap-anywhere">
                          {ids === undefined
                            ? t("No custom role")
                            : !ids.length
                              ? t("Role revoked")
                              : [
                                  ...assigned.map(({ name }) => name),
                                  ...(missing ? [t("Unavailable role")] : []),
                                ].join(" · ")}
                        </span>
                      }
                      showActions
                      actions={
                        <Button
                          size="sm"
                          className={rowButton}
                          disabled={
                            !ready ||
                            missing ||
                            (supportsSets && !data?.assignment_sets) ||
                            (device.role === "member"
                              ? !roles.length && (!supportsSets || ids !== undefined)
                              : !assigned.length)
                          }
                          onClick={() => setEditing({ kind: "assign", device })}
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
        (editing.kind === "remove" ? (
          <RemoveRole
            room={room}
            role={editing.role}
            roles={data.roles}
            agents={agents.data}
            review={preview.data}
            previewError={preview.error}
            ready={ready}
            stale={
              editing.data !== data ||
              editing.agents !== agents.data ||
              editing.devices.some(
                (device) =>
                  canAssignRoles(device, room.id) &&
                  assignedRoleIds(editing.data, device.id)?.includes(editing.role.id) &&
                  !sameAssignmentTarget(
                    device,
                    devices.find(({ id }) => id === device.id),
                    room.id,
                  ),
              )
            }
            close={close}
            afterSave={afterSave}
            refresh={refresh}
          />
        ) : editing.kind === "assign" ? (
          supportsSets ? (
            <AssignRoleSet
              room={room}
              device={editing.device}
              currentDevice={currentDevice}
              data={data}
              agents={agents.data}
              ready={ready}
              close={close}
              afterSave={afterSave}
              refresh={refresh}
            />
          ) : (
            <AssignLegacyRole
              room={room}
              device={editing.device}
              data={data}
              agents={agents.data}
              close={close}
              afterSave={afterSave}
              ready={ready}
              stale={!sameAssignmentTarget(editing.device, currentDevice, room.id)}
              refresh={refresh}
            />
          )
        ) : (
          <EditRole
            room={room}
            role={editing.role}
            agents={agents.data}
            members={
              editing.role
                ? roster.filter((device) => assignedRoleIds(data, device.id)?.includes(editing.role!.id))
                : []
            }
            close={close}
            afterSave={afterSave}
            ready={ready}
            stale={
              !!editing.role &&
              data.roles.find(({ id }) => id === editing.role?.id)?.revision !== editing.role.revision
            }
            refresh={refresh}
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
  afterSave,
  ready,
  stale,
  refresh,
}: {
  room: Workspace;
  role?: DeviceCustomRole;
  agents: Agent[];
  members: Device[];
  close: () => void;
  afterSave: () => void;
  ready: boolean;
  stale: boolean;
  refresh: () => void;
}) {
  const [name, setName] = useState(role?.name ?? "");
  const [levels, setLevels] = useState<RoleLevels>(role?.agents ?? {});
  const [review, setReview] = useState<{ input: Input<"devices.save_custom_role">; members: string[] }>();
  const save = useAction("devices.save_custom_role", { onSuccess: afterSave, quiet: true });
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
            <Button
              kind="primary"
              busy={save.isPending}
              disabled={!ready || stale}
              onClick={() => save.mutate(review.input)}
            >
              {t("Save custom role")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            disabled={!ready || stale || !name.trim()}
            onClick={() =>
              setReview({
                input: {
                  workspace_id: room.id,
                  review: role ? roleRef(role) : null,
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
        {stale ? (
          <RoleReviewIssue stale error={null} refresh={refresh} />
        ) : (
          save.error && <ErrorNote error={save.error} />
        )}
      </div>
    </Dialog>
  );
}
