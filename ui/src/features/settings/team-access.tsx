import { useState } from "react";
import type { Device, DeviceTeam, PendingPairing, Workspace } from "@/contracts";
import { useAction, useHas, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Time, confirm, useNow } from "@/kit";
import { useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { ChangeWorkspaces } from "./device-workspaces";
import { TeamAgentLimits } from "./team-agent-limits";
import { TeamOwnerAccess } from "./team-owner-access";
import { TeamRemoval, type TeamRemovalTarget } from "./team-removal";
import { sameAccess } from "./team-setup";

export type ExtraDevice = { team: string; personal: string; shared: string; name: string; source: string };
type Props = {
  teams: DeviceTeam[];
  workspaces: Workspace[];
  devices: Device[];
  pending: PendingPairing[];
  add: (d: ExtraDevice) => void;
};

/** Names are labels. Never silently infer that an old device with a matching label belongs here. */
export function TeamAccess({ teams, workspaces, devices, pending, add }: Props) {
  const supported = useHas("devices.confirm_team_device");
  const owner = useOwner();
  const workspace = useWorkspace();
  const { data: operations } = useOperations();
  const removalSupported =
    operations?.has("devices.preview_remove_team_member") && operations.has("devices.remove_team_member");
  const teamAgentsSupported =
    operations?.has("devices.review_team_agents") && operations.has("devices.limit_team_agents");
  const ownerAccessSupported =
    operations?.has("devices.review_owner_access") && operations.has("devices.end_owner_access");
  const [editing, set] = useState<Device>();
  const [limiting, setLimiting] = useState<TeamRemovalTarget>();
  const [removing, setRemoving] = useState<TeamRemovalTarget>();
  const approve = useAction("devices.confirm_team_device");
  const now = useNow(true);
  if (!supported || !teams.length) return null;
  const room = (id: string) => workspaces.find((w) => w.id === id && w.state === "active");
  const grant = (d: { workspaces?: string[] | null }, id: string) =>
    !d.workspaces || d.workspaces.includes(id);
  return (
    <section className="mt-4 space-y-3">
      <h3 className="font-semibold">{t("Personal workspace access")}</h3>
      <p className="text-sm text-fg2">
        {t(
          "Owners can read all chats. Give an extra device only to the same person. It can read their earlier work.",
        )}
      </p>
      {owner &&
        operations?.has("devices.review_team_admin") &&
        teams.some((team) => team.shared_id === workspace.id) && (
          <p>
            <Link className="text-sm underline" to="/settings/team-admin">
              {t("Team admin")}
            </Link>
          </p>
        )}
      {owner && ownerAccessSupported && <TeamOwnerAccess />}
      {teams.flatMap((team) =>
        (
          [
            [team.first_id, team.first_name],
            [team.second_id, team.second_name],
          ] as const
        ).map(([id, name]) => {
          const shared = room(team.shared_id),
            personal = room(id);
          const readers = devices.filter((d) => !d.revoked_at && d.role !== "owner" && grant(d, id));
          const legacy = readers.filter((d) => d.team_room !== id);
          const waiting = pending.filter((p) => p.expires_at > now && p.role !== "owner" && grant(p, id));
          const confirmed = readers.some(
            (d) => !d.directory_managed && d.team_room === id && d.workspaces?.includes(workspace.id),
          );
          const removable =
            owner &&
            removalSupported &&
            shared?.id === workspace.id &&
            (confirmed ||
              waiting.some(
                (p) => p.role === "member" && p.team_room === id && p.workspaces?.includes(shared.id),
              ));
          const earlier = waiting.some((p) => p.team_room !== id);
          if (!readers.length && !earlier && !removable) return null;
          return (
            <section
              aria-label={t("Access for {name}", { name })}
              key={id}
              className="space-y-2 rounded-lg border border-line p-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <h4 className="font-semibold">{personal?.name ?? name}</h4>
                  <p className="text-sm text-fg2">{shared?.name}</p>
                </div>
                <div className="flex flex-wrap gap-2">
                  {owner && teamAgentsSupported && shared?.id === workspace.id && confirmed && (
                    <Button
                      size="sm"
                      onClick={() => setLimiting({ workspace_id: workspace.id, personal_id: id, name })}
                    >
                      {t("Review agent access for {name}", { name })}
                    </Button>
                  )}
                  {removable && (
                    <Button
                      size="sm"
                      onClick={() => setRemoving({ workspace_id: workspace.id, personal_id: id, name })}
                    >
                      {t("Review removal of {name} from this workspace", { name })}
                    </Button>
                  )}
                </div>
              </div>
              {!!legacy.length && (
                <p role="alert" className="text-sm font-medium text-fail">
                  {t(
                    "An earlier login can read this personal workspace. Access has not changed. Check the device with {name} or remove access.",
                    { name },
                  )}
                </p>
              )}
              {earlier && (
                <p role="alert" className="text-sm text-fail">
                  {t("An old invitation cannot be used here. Cancel it under Unused codes.")}
                </p>
              )}
              {readers.map((d) => {
                const known = d.team_room === id;
                const verify = async () => {
                  if (
                    await confirm({
                      title: t("Is {device} used by {name}?", { device: d.name, name }),
                      about: t(
                        "This login can already read {personal} and {shared}. Confirm only after checking the device with the person.",
                        { personal: personal?.name ?? name, shared: shared?.name ?? "" },
                      ),
                      action: t("Confirm device"),
                    })
                  ) {
                    approve.mutate({
                      id: d.id,
                      name: d.name,
                      role: d.role,
                      personal_id: id,
                      shared_id: team.shared_id,
                      member: name,
                    });
                  }
                };
                return (
                  <div
                    key={d.id}
                    className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2 text-sm"
                  >
                    <div>
                      <p>
                        {d.name} · {d.role === "member" ? t("Member") : t("Viewer")}
                      </p>
                      <span className="text-fg2">
                        {d.platform} · <Time at={d.created_at} /> ·{" "}
                        {known ? t("Confirmed") : t("Needs review")}
                      </span>
                    </div>
                    {known &&
                      d.role === "member" &&
                      shared &&
                      personal &&
                      grant(d, shared.id) &&
                      !legacy.length &&
                      !waiting.length && (
                        <Button
                          size="sm"
                          onClick={() =>
                            add({ team: team.id, name, personal: id, shared: shared.id, source: d.id })
                          }
                        >
                          {t("Add another device for {name}", { name })}
                        </Button>
                      )}
                    {!known && (
                      <div className="flex flex-wrap gap-2">
                        <Button size="sm" onClick={() => set(d)}>
                          {t("Limit access")}
                        </Button>
                        {shared && personal && sameAccess(d.workspaces, team.shared_id, id) && (
                          <Button size="sm" busy={approve.isPending} onClick={() => void verify()}>
                            {t("Confirm device")}
                          </Button>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </section>
          );
        }),
      )}
      {editing && <ChangeWorkspaces d={editing} onClose={() => set(undefined)} />}
      {owner && teamAgentsSupported && limiting?.workspace_id === workspace.id && (
        <TeamAgentLimits key={limiting.personal_id} target={limiting} close={() => setLimiting(undefined)} />
      )}
      {owner !== false && removalSupported && removing?.workspace_id === workspace.id && (
        <TeamRemoval target={removing} close={() => setRemoving(undefined)} />
      )}
    </section>
  );
}
