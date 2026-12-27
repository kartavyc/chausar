import { useState } from "react";
import type { Device, Workspace } from "@/contracts";
import { useAction, useOp, useWorkspace, WorkspaceScope } from "@/engine";
import type { AgentAccessLevel, AgentAssignments } from "@/engine/ops";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import { Button, Dialog, Field, Load, Select } from "@/kit";

type DeviceWithAgents = Device & { agents?: Partial<Record<string, AgentAssignments>> };

export function ChangeDeviceAgents({
  device,
  workspaces,
  close,
}: {
  device: DeviceWithAgents;
  workspaces: Workspace[];
  close: () => void;
}) {
  const here = useWorkspace();
  const rooms = workspaces.filter((room) => device.workspaces?.includes(room.id) ?? true);
  const [selected, select] = useState(rooms.find((room) => room.id === here.id)?.id ?? rooms[0]?.id);
  const room = rooms.find((room) => room.id === selected);
  if (!room) {
    return (
      <Dialog open onOpenChange={(open) => !open && close()} title={t("Agents it can use")} width="sm">
        <p>{t("Give this device access to an active workspace first.")}</p>
      </Dialog>
    );
  }
  return (
    <WorkspaceScope workspace={room}>
      <EditAssignments
        key={room.id}
        device={device}
        room={room}
        rooms={rooms}
        workspaces={workspaces}
        select={select}
        close={close}
      />
    </WorkspaceScope>
  );
}

function EditAssignments({
  device,
  room,
  rooms,
  workspaces,
  select,
  close,
}: {
  device: DeviceWithAgents;
  room: Workspace;
  rooms: Workspace[];
  workspaces: Workspace[];
  select: (id: string) => void;
  close: () => void;
}) {
  const saved = device.agents?.[room.id];
  const [mode, setMode] = useState<"all" | "chosen">(saved ? "chosen" : "all");
  const [levels, setLevels] = useState<AgentAssignments>(saved ?? {});
  const agents = useOp("agents.list", { include_archived: true }, { enabled: mode === "chosen" });
  const save = useAction("devices.set_agents", { onSuccess: close });
  const options: { value: AgentAccessLevel; label: string }[] = [
    { value: "none", label: t("No access") },
    { value: "view", label: t("Read chats") },
  ];
  if (device.role === "member") {
    options.push({ value: "chat", label: t("Read and chat") }, { value: "manage", label: t("Manage agent") });
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !save.isPending && close()}
      title={t("Agents {name} can use", { name: device.name })}
      width="sm"
      actions={
        <Button
          kind="primary"
          busy={save.isPending}
          disabled={mode === "chosen" && !agents.isSuccess}
          onClick={() => {
            const visible =
              mode === "chosen"
                ? Object.fromEntries(
                    (agents.data ?? []).map(({ id }) => [
                      id,
                      device.role === "viewer" && levels[id] && levels[id] !== "none"
                        ? "view"
                        : (levels[id] ?? "none"),
                    ]),
                  )
                : null;
            save.mutate({ id: device.id, workspace_id: room.id, agents: visible });
          }}
        >
          {t("Save")}
        </Button>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label={t("Workspace")}>
          <Select
            value={room.id}
            onChange={select}
            disabled={rooms.length < 2 || save.isPending}
            options={rooms.map((item) => ({ value: item.id, label: workspaceName(item, workspaces) }))}
          />
        </Field>
        <Field label={t("Agent access")}>
          <Select
            value={mode}
            onChange={setMode}
            disabled={save.isPending}
            options={[
              { value: "all", label: t("All agents its role allows") },
              { value: "chosen", label: t("Only selected agents") },
            ]}
          />
        </Field>
        {mode === "chosen" && (
          <>
            <p className="text-sm text-fg2">
              {t("New agents stay hidden until you give this device access.")}
            </p>
            <Load query={agents}>
              {(list) =>
                list.length ? (
                  list.map((agent) => {
                    const level = levels[agent.id] ?? "none";
                    return (
                      <Field key={agent.id} label={agent.name}>
                        <Select
                          value={device.role === "viewer" && level !== "none" ? "view" : level}
                          onChange={(value) => setLevels((before) => ({ ...before, [agent.id]: value }))}
                          options={options}
                          disabled={save.isPending}
                        />
                      </Field>
                    );
                  })
                ) : (
                  <p>{t("There are no agents in this workspace.")}</p>
                )
              }
            </Load>
          </>
        )}
        <p className="text-sm text-fg2">{t("This device reconnects with the access you save.")}</p>
      </div>
    </Dialog>
  );
}
