import { useState } from "react";
import type { Device, Output, Pairing, Workspace } from "@/contracts";
import { asError, useAction, useCall, useEvents, useOp } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import {
  Button,
  CopyButton,
  Dialog,
  Field,
  Input,
  List,
  Row,
  Section,
  Select,
  confirm,
  toastError,
  useNow,
} from "@/kit";
import { SettingTarget } from "./target";

type Directory = NonNullable<Output<"devices.directories">>[number];
type Member = Directory["members"][number];

export function Directories({ devices }: { devices: Device[] }) {
  const directories = useOp("devices.directories", {}, { topics: ["devices"] });
  const rooms =
    useOp("workspaces.list", {}).data?.filter((w) => w.state === "active" && w.kind === "business") ?? [];
  const [setup, show] = useState<Directory | "new">();
  const remove = useAction("devices.directory_remove");
  if (!directories.data) return null;
  const disconnect = async (d: Directory) => {
    if (
      await confirm({
        title: t("Disconnect {name}?", { name: d.name }),
        about: t(
          "This deletes the directory list, cancels unused codes and signs out every device paired through this directory.",
        ),
        action: t("Disconnect"),
        danger: true,
      })
    )
      remove.mutate({ directory: d.id });
  };
  return (
    <SettingTarget name="company-directories" className="mb-10 last:mb-0">
      <Section
        title={t("Company directories")}
        aside={<Button onClick={() => show("new")}>{t("Connect a directory")}</Button>}
      >
        <p className="mb-3 text-sm text-fg2">
          {t(
            "Use SCIM to manage a list of members. Verify each person before giving them a pairing code. Turning off a member signs out their directory devices.",
          )}
        </p>
        {directories.data.map((d) => {
          const room = rooms.find((w) => w.id === d.room);
          return (
            <details key={d.id} className="border-t border-line py-3">
              <summary className="cursor-pointer wrap-anywhere font-medium">
                {d.name} · {room ? workspaceName(room, rooms) : t("Workspace unavailable")}
              </summary>
              <div className="my-2 flex flex-wrap gap-2">
                <Button onClick={() => show(d)}>{t("Replace token")}</Button>
                <Button disabled={remove.isPending} onClick={() => void disconnect(d)}>
                  {t("Disconnect")}
                </Button>
              </div>
              {d.members.length === 0 && (
                <p className="text-fg2">{t("Waiting for the directory to send members.")}</p>
              )}
              <List>
                {d.members.map((m) => (
                  <Row
                    key={m.id}
                    title={<bdi>{m.username}</bdi>}
                    sub={[
                      m.active ? t("Active") : t("Inactive"),
                      m.external_id,
                      ...devices
                        .filter((device) => m.devices.includes(device.id))
                        .map((device) => device.name),
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                    showActions
                    actions={
                      room &&
                      m.active && (
                        <Invite
                          key={m.revision}
                          directory={d}
                          member={m}
                          workspace={workspaceName(room, rooms)}
                          devices={devices}
                        />
                      )
                    }
                  />
                ))}
              </List>
            </details>
          );
        })}
        {setup && <Setup directory={setup} rooms={rooms} close={() => show(undefined)} />}
      </Section>
    </SettingTarget>
  );
}

// Keep the one-time bearer out of the mutation cache and discard it on close.
function Setup({
  directory,
  rooms,
  close,
}: {
  directory: Directory | "new";
  rooms: Workspace[];
  close: () => void;
}) {
  const call = useCall();
  const [name, setName] = useState("");
  const [room, choose] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [token, setToken] = useState("");
  const create = directory === "new";
  const issue = async () => {
    setBusy(true);
    try {
      const response = create
        ? await call("devices.directory_add", { name: name.trim(), room: room! })
        : await call("devices.directory_rotate", { directory: directory.id });
      setToken(response.token);
    } catch (e) {
      toastError(asError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={create ? t("Connect a directory") : t("Replace the token for {name}", { name: directory.name })}
      width="sm"
      actions={
        token ? (
          <Button onClick={close}>{t("Done")}</Button>
        ) : (
          <Button
            kind="primary"
            busy={busy}
            disabled={create && (!name.trim() || !rooms.some((w) => w.id === room))}
            onClick={() => void issue()}
          >
            {create ? t("Create token") : t("Replace token")}
          </Button>
        )
      }
    >
      {token ? (
        <div className="space-y-3">
          <p>
            {t(
              "Use this server’s HTTPS address with /scim/v2 as the base path. Copy this bearer token to your directory now. It will only appear once.",
            )}
          </p>
          <div className="flex items-center gap-2">
            <code className="break-all text-sm">{token}</code>
            <CopyButton text={token} label={t("Copy token")} />
          </div>
        </div>
      ) : create ? (
        <div className="space-y-3">
          <Field label={t("Directory name")}>
            <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} />
          </Field>
          <Field label={t("Business workspace")}>
            <Select
              value={room}
              onChange={choose}
              options={rooms.map((w) => ({ value: w.id, label: workspaceName(w, rooms) }))}
            />
          </Field>
          <p className="text-fg2">
            {rooms.length
              ? t("Paired members can work only in this workspace. This does not set up company sign-in.")
              : t("Create a business workspace first.")}
          </p>
        </div>
      ) : (
        <p>{t("The old token will stop working immediately. Paired devices will stay connected.")}</p>
      )}
    </Dialog>
  );
}

function Invite({
  directory,
  member,
  workspace,
  devices,
}: {
  directory: Directory;
  member: Member;
  workspace: string;
  devices: Device[];
}) {
  const [open, show] = useState(false);
  return (
    <>
      <Button onClick={() => show(true)}>{t("Pair a device")}</Button>
      {open && (
        <PairMember
          directory={directory}
          member={member}
          workspace={workspace}
          devices={devices}
          close={() => show(false)}
        />
      )}
    </>
  );
}

function PairMember({
  directory,
  member,
  workspace,
  devices,
  close,
}: {
  directory: Directory;
  member: Member;
  workspace: string;
  devices: Device[];
  close: () => void;
}) {
  const call = useCall();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [offer, setOffer] = useState<Pairing>();
  const now = useNow(true);
  const [cancelled, setCancelled] = useState<string>();
  useEvents((event) => {
    if (event.topic === "devices" && event.kind === "cancelled" && event.entity_id === offer?.id) {
      setCancelled(event.entity_id);
    }
  });
  const redeemed = offer && devices.find((d) => d.pairing_id === offer.id);
  const joined = redeemed && !redeemed.revoked_at;
  const live = offer && !redeemed && cancelled !== offer.id && offer.expires_at > now;
  const act = async () => {
    setBusy(true);
    try {
      if (offer) {
        if (live) await call("devices.pair_cancel", { id: offer.id });
        close();
      } else {
        setOffer(
          await call("devices.directory_pair", {
            directory: directory.id,
            member: member.id,
            revision: member.revision,
            room: directory.room,
            device_name: name.trim(),
          }),
        );
      }
    } catch (e) {
      toastError(asError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o && !busy) {
          if (live) void act();
          else close();
        }
      }}
      title={t("Pair a device")}
      width="sm"
      actions={
        <Button kind="primary" busy={busy} disabled={!name.trim()} onClick={() => void act()}>
          {offer ? (live ? t("Cancel code") : t("Done")) : t("Make a code")}
        </Button>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        <p>
          {directory.name} · <bdi>{member.username}</bdi>
        </p>
        <p className="text-sm text-fg2">
          {member.external_id && <bdi>{member.external_id} · </bdi>}
          {member.id}
        </p>
        <p>
          {t(
            "Member access to {workspace} only. Verify the person independently and share the code privately.",
            { workspace },
          )}
        </p>
        {offer ? (
          live ? (
            <>
              <p className="flex items-center gap-2 font-mono text-xl">
                {offer.code}
                <CopyButton text={offer.code} label={t("Copy the code")} />
              </p>
              <p className="text-fg2">
                {t("Waiting. The code works for {n} more minutes.", {
                  n: Math.ceil((offer.expires_at - now) / 60000),
                })}
              </p>
            </>
          ) : (
            <p role="status">{joined ? t("Device joined") : t("This code is no longer active.")}</p>
          )
        ) : (
          <Field label={t("Device name shown in the workspace")}>
            <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} />
          </Field>
        )}
      </div>
    </Dialog>
  );
}
