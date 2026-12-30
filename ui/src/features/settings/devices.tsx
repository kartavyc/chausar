import { chooseServer, serverLabel } from "@/shell/server-choice";
import { Directories } from "./directories";
import { ChangeDeviceAgents } from "./device-agents";
import { DeviceCustomRoles } from "./device-custom-roles";
import { AccessHistory } from "./access-history";
import type { ExtraDevice } from "./team-access";
import { MemberPhoneLink, useTicket } from "./ticket";
import { TwoPeople } from "./two-people";
import { Ellipsis, Plus } from "lucide-react";
import { useState } from "react";
import type { Device, Pairing, Role } from "@/contracts";
import { useAction, useCurrentServer, useEvents, useHas, useOp } from "@/engine";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { removeServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import {
  ChangeWorkspaces,
  type Seeing,
  WorkspacePick,
  seesShort,
  seesSentence,
  useFirstSeeing,
} from "./device-workspaces";
import {
  Button,
  Choices,
  CopyButton,
  Dialog,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Menu,
  Row,
  Section,
  Spinner,
  StateLabel,
  Time,
  confirm,
  toast,
  useNow,
  useStore,
} from "@/kit";
import { SettingTarget } from "./target";

const roles: Record<Role, { label: string; hint: string }> = {
  owner: {
    label: "Everything",
    hint: "Sees every workspace and can do all you can, including pairing others.",
  },
  member: {
    label: "Work with it",
    hint: "Sees the workspaces you choose, talks to agents and does the work there. Deletes nothing for good: moving to the trash, archiving and pausing still work. Changes no limits, answers no requests, adds no agents and changes no settings.",
  },
  viewer: { label: "Look only", hint: "Sees the workspaces you choose and only looks." },
};

export function Devices() {
  const devices = useOp("devices.list", {});
  const [adding, setAdding] = useState<boolean | ExtraDevice>(false);
  return (
    <>
      <SettingTarget name="paired-devices" className="mb-10 last:mb-0">
        <Section
          title={t("Paired with this Chausar")}
          aside={
            <div className="flex flex-wrap gap-2">
              <AccessHistory devices={devices.error ? undefined : devices.data} />
              <Button icon={Plus} onClick={() => setAdding(true)}>
                {t("Add a device")}
              </Button>
            </div>
          }
        >
          <Load
            query={devices}
            empty={
              <p className="py-2 text-fg2">
                {t("Only this computer so far. Add your phone to answer from anywhere.")}
              </p>
            }
            isEmpty={(l) => !l.some((d) => !d.revoked_at)}
          >
            {(list) => (
              <List>
                {list
                  .filter((d) => !d.revoked_at)
                  .map((d) => (
                    <DeviceRow key={d.id} d={d} />
                  ))}
              </List>
            )}
          </Load>
        </Section>
      </SettingTarget>
      <DeviceCustomRoles devices={devices.data ?? []} />
      <TwoPeople devices={devices.data ?? []} add={setAdding} />
      <Directories devices={devices.data ?? []} />
      <Known />
      {adding && (
        <Pair
          extra={typeof adding === "object" ? adding : undefined}
          known={devices.data ?? []}
          onClose={() => setAdding(false)}
        />
      )}
    </>
  );
}

function DeviceRow({ d }: { d: Device }) {
  const [naming, setNaming] = useState<string | null>(null);
  const [seeing, setSeeing] = useState(false);
  const [choosingAgents, setChoosingAgents] = useState(false);
  const canChooseAgents = useHas("devices.set_agents");
  // Taking the owner role away, or changing a device paired before anyone could choose, asks which
  // workspaces it sees in the same step.
  const [demoting, setDemoting] = useState<Role | null>(null);
  const all = useOp("workspaces.list", {}).data?.filter((w) => w.state === "active") ?? [];
  const rename = useAction("devices.rename", { onSuccess: () => setNaming(null) });
  const role = useAction("devices.set_role");
  const changeRole = async (next: Role) => {
    if (next === d.role) return;
    if (next === "owner") {
      if (
        !(await confirm({
          title: t("Give {name} owner access?", { name: d.name }),
          about: t(
            "This device will see all personal and shared workspaces, use every agent and be able to add other owners.",
          ),
          action: t("Give owner access"),
          danger: true,
        }))
      )
        return;
    } else if (d.role === "owner" || d.before_choosing) {
      setDemoting(next);
      return;
    }
    role.mutate({ id: d.id, role: next });
  };
  const revoke = useAction("devices.revoke", {
    onSuccess: () => toast(t("{name} was removed", { name: d.name })),
  });
  const remove = async () => {
    const yes = await confirm({
      title: t("Remove {name}?", { name: d.name }),
      about: t("It is signed out at once. It can only come back with a new code."),
      action: t("Remove"),
      danger: true,
    });
    if (yes) revoke.mutate({ id: d.id });
  };
  return (
    <Row
      stack
      title={d.name}
      sub={[
        t("Device {id}", { id: d.id.slice(-8) }),
        t(roles[d.role].label),
        seesShort(d, all),
        d.directory_managed && t("Directory device"),
        d.platform,
      ]
        .filter(Boolean)
        .join(" · ")}
      meta={
        d.live ? (
          <StateLabel state="on" words={{ on: ["done", "Connected now"] }} />
        ) : d.last_seen_at ? (
          <Time at={d.last_seen_at} />
        ) : null
      }
      showActions
      actions={
        <>
          <Menu
            label={t("Change {name}", { name: d.name })}
            trigger={
              <IconButton
                id={d.history_ref ? "paired-" + d.history_ref : undefined}
                icon={Ellipsis}
                label={t("Change {name}", { name: d.name })}
              />
            }
            items={[
              { label: t("Rename"), onSelect: () => setNaming(d.name) },
              ...(d.directory_managed
                ? []
                : [
                    ...(d.role === "owner"
                      ? []
                      : [{ label: t("Workspaces it sees"), onSelect: () => setSeeing(true) }]),
                    { heading: t("It can") },
                    ...(Object.keys(roles) as Role[]).map((r) => ({
                      label: t(roles[r].label),
                      hint: t(roles[r].hint),
                      checked: d.role === r,
                      onSelect: () => void changeRole(r),
                    })),
                  ]),
              ...(canChooseAgents && d.role !== "owner"
                ? [{ label: t("Agents it can use"), onSelect: () => setChoosingAgents(true) }]
                : []),
              "separator",
              { label: t("Remove"), danger: true, onSelect: () => void remove() },
            ]}
          />
          {choosingAgents && (
            <ChangeDeviceAgents device={d} workspaces={all} close={() => setChoosingAgents(false)} />
          )}
          {seeing && <ChangeWorkspaces d={d} onClose={() => setSeeing(false)} />}
          {demoting && <ChangeWorkspaces d={d} role={demoting} onClose={() => setDemoting(null)} />}
          <Dialog
            open={naming !== null}
            onOpenChange={(o) => !o && setNaming(null)}
            title={t("Rename")}
            width="sm"
            actions={
              <Button kind="primary" type="submit" form="rename" busy={rename.isPending}>
                {t("Save")}
              </Button>
            }
          >
            <form
              id="rename"
              onSubmit={(e) => {
                e.preventDefault();
                if (naming?.trim()) rename.mutate({ id: d.id, name: naming.trim() });
              }}
            >
              <Field label={t("Name")}>
                <Input
                  autoFocus
                  value={naming ?? ""}
                  maxLength={80}
                  onChange={(e) => setNaming(e.target.value)}
                />
              </Field>
            </form>
          </Dialog>
        </>
      }
    />
  );
}

/** A one-time code, shown as a picture to scan. Closes itself when the device has joined. */
function Pair({ known, onClose, extra }: { known: Device[]; onClose: () => void; extra?: ExtraDevice }) {
  const [role, setRole] = useState<Role>("member");
  const [seeing, setSeeing] = useState<Seeing>(useFirstSeeing());
  const all = useOp("workspaces.list", {}).data?.filter((w) => w.state === "active") ?? [];
  const origin = useCurrentServer().url;
  const source =
    extra &&
    known.find(
      (d) =>
        d.id === extra.source &&
        d.role === "member" &&
        !d.revoked_at &&
        d.team_room === extra.personal &&
        d.workspaces?.includes(extra.shared) &&
        d.workspaces.includes(extra.personal),
    );
  const ask = () =>
    start.mutate(
      extra
        ? {
            origin,
            role: "member",
            name: extra.name,
            team_id: extra.team,
            additional_device_for: extra.source,
            workspaces: [extra.shared, extra.personal],
          }
        : role === "owner"
          ? { role, every: true, origin }
          : { role, ...seeing, origin },
    );
  const start = useAction("devices.pair_start");
  const cancel = useAction("devices.pair_cancel", { onSuccess: onClose });
  const code = start.data;
  // Several tabs can issue identical invitations. Only this exact redemption counts.
  const redeemed = code && known.find((d) => d.pairing_id === code.id);
  const joined = redeemed?.revoked_at == null ? redeemed : undefined;
  const [cancelled, setCancelled] = useState<string>();
  useEvents((event) => {
    if (event.topic === "devices" && event.kind === "cancelled" && code?.id === event.entity_id) {
      setCancelled(event.entity_id);
    }
  });
  const inactive = Boolean(code && (redeemed || cancelled === code.id));
  const close = () => {
    if (start.isPending || cancel.isPending) return;
    if (code && !inactive && code.expires_at > Date.now()) cancel.mutate({ id: code.id });
    else onClose();
  };
  if (joined)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title={t("{name} is connected", { name: joined.name })}
        width="sm"
        actions={
          <Button kind="primary" onClick={onClose}>
            {t("Done")}
          </Button>
        }
      >
        <p>{t("It can: {what}.", { what: t(roles[joined.role].label).toLowerCase() })}</p>
        <p className="mt-1 text-fg2">{t("It sees: {what}.", { what: seesShort(joined, all) })}</p>
      </Dialog>
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={extra ? t("Add another device for {name}", { name: extra.name }) : t("Add a device")}
      width="sm"
      actions={
        code ? (
          <>
            {cancel.isError && <Button onClick={onClose}>{t("Leave codes to expire")}</Button>}
            <Button busy={cancel.isPending} onClick={close}>
              {t("Cancel")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            busy={start.isPending}
            disabled={extra ? !source : role !== "owner" && !seeing.every && seeing.workspaces.length === 0}
            onClick={ask}
          >
            {t("Make a code")}
          </Button>
        )
      }
    >
      {code ? (
        inactive ? (
          <div className="flex flex-col items-start gap-3">
            <p>{t("This code is no longer active.")}</p>
            <Button onClick={ask}>{t("Make a new one")}</Button>
          </div>
        ) : (
          <Show code={code} onAgain={ask} />
        )
      ) : extra ? (
        <div className="space-y-3">
          <p>{t("Share this code only with {name}. Both devices will keep access.", { name: extra.name })}</p>
          {source ? (
            <p className="text-fg2 wrap-anywhere">
              {t("This copies the custom roles and agent limits of {device} for these two workspaces.", {
                device: source.name,
              })}{" "}
              {source.platform} · <Time at={source.created_at} />
            </p>
          ) : (
            <p role="alert">
              {t("Device access changed. Close this window and check the member’s devices.")}
            </p>
          )}
          <p>{seesSentence("member", { every: false, workspaces: [extra.shared, extra.personal] }, all)}</p>
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <Choices
            label={t("What it can do")}
            value={role}
            onChange={setRole}
            options={(["member", "viewer", "owner"] as const).map((r) => ({
              value: r,
              label: t(roles[r].label),
              hint: t(roles[r].hint),
            }))}
          />
          {role !== "owner" && <WorkspacePick value={seeing} onChange={setSeeing} />}
          <p className="text-fg2">{seesSentence(role, seeing, all)}</p>
        </div>
      )}
    </Dialog>
  );
}

function Show({ code, onAgain }: { code: Pairing; onAgain: () => void }) {
  const now = useNow(true);
  const ticket = useTicket(code);
  const left = code.expires_at - now;
  if (left <= 0)
    return (
      <div className="flex flex-col items-start gap-3">
        <p>{t("That code has run out.")}</p>
        <Button onClick={onAgain}>{t("Make a new one")}</Button>
      </div>
    );
  return (
    <div className="flex flex-col items-center gap-4 text-center">
      {!ticket ? (
        <p>{t("Open Chausar at its approved HTTPS address to make a link or QR code.")}</p>
      ) : ticket.local ? (
        <div className="flex flex-col gap-2 self-stretch text-left">
          <p>{t("This address only works on this computer. Use separate browser profiles here.")}</p>
          <p>{t("For another device, open Chausar at the secure address provided by the owner.")}</p>
          <p className="mt-2 text-fg2">{t("For another browser on this computer, use this code.")}</p>
        </div>
      ) : (
        code.qr_svg && (
          <>
            {/* A picture, not markup, so nothing in it can run. White behind it or cameras fail. */}
            <img
              alt={t("Code to scan with the camera")}
              src={`data:image/svg+xml;utf8,${encodeURIComponent(code.qr_svg)}`}
              className="size-52 rounded-md bg-[#fff] p-2"
            />
            <p className="text-fg2">
              {t("Scan it with the phone’s camera, or open {address} and type", {
                address: ticket.origin + "/pair",
              })}
            </p>
          </>
        )
      )}
      <MemberPhoneLink code={code} />
      <p className="flex items-center gap-1 font-mono text-xl tracking-widest">
        {code.code}
        <CopyButton
          text={ticket?.url ?? code.code}
          label={ticket ? t("Copy the link") : t("Copy the code")}
        />
      </p>
      <p className="flex items-center gap-2 text-sm text-mute" role="status">
        <Spinner /> {t("Waiting. The code works for {n} more minutes.", { n: Math.ceil(left / 60_000) })}
      </p>
    </div>
  );
}

/** Other Chausars this device knows, such as one on a server. */
function Known() {
  const saved = useStore(servers);
  usePrivateOnly();
  const here = useCurrentServer();
  if (saved.servers.length < 2) return null;
  return (
    <Section title={t("Other Chausars this device can open")}>
      <List>
        {saved.servers
          .filter((s) => s.id !== here.id)
          .map((s) => (
            <Row
              key={s.id}
              title={serverLabel(s)}
              sub={s.url}
              showActions
              actions={
                <>
                  <Button disabled={!canConnect(s.url)} onClick={() => chooseServer(s)}>
                    {canConnect(s.url) ? t("Open") : t("Private addresses only")}
                  </Button>
                  {window.__CHAUSAR__?.url !== s.url && (
                    <Button kind="ghost" onClick={() => removeServer(s)}>
                      {t("Forget")}
                    </Button>
                  )}
                </>
              }
            />
          ))}
      </List>
    </Section>
  );
}
