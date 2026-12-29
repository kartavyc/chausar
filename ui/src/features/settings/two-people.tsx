import { TeamAccess, type ExtraDevice } from "./team-access";
import { TicketLink } from "./ticket";
import { Users } from "lucide-react";
import { useState } from "react";
import type { Device, DeviceTeam, Workspace } from "@/contracts";
import { useCurrentServer, useEngine, useEvents, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, CopyButton, Dialog, Field, Input, Section, useNow } from "@/kit";
import { TeamSetup, validTeam, type Member, type Rooms } from "./team-setup";

import { SavedTeams, UnusedCodes, SelectRooms, savedRooms } from "./team-recovery";
import { SettingTarget } from "./target";

export function TwoPeople({ devices, add }: { devices: Device[]; add: (d: ExtraDevice) => void }) {
  const [open, setOpen] = useState<"new" | "recover" | DeviceTeam | null>(null);
  const workspaces = useOp("workspaces.list", {}).data ?? [];
  const saved = useOp("devices.teams", {}, { topics: ["devices"] });
  const pending = useOp("devices.pairings", {}, { topics: ["devices"], every: 30000 });
  const supported = useHasAll([
    "devices.team_create",
    "devices.teams",
    "devices.pairings",
    "conversations.team_chat",
    "conversations.get",
    "conversations.create",
    "devices.pair_start",
    "devices.pair_cancel",
  ]);
  if (!supported)
    return <p className="text-fg2">{t("Update Chausar to set up two people and review unused codes.")}</p>;
  return (
    <>
      <UnusedCodes pending={pending.data ?? []} workspaces={workspaces} />
      <SettingTarget name="team-setup" className="mb-10 last:mb-0">
        <Section title={t("A team of two")}>
          <p className="mb-3 text-fg2">
            {t("Start with one shared workspace, two separate personal workspaces and a chat in each.")}
          </p>
          <div className="flex flex-wrap gap-2">
            <Button icon={Users} onClick={() => setOpen("new")}>
              {t("Set up two people")}
            </Button>
            <Button kind="ghost" onClick={() => setOpen("recover")}>
              {t("Recover an earlier setup")}
            </Button>
          </div>
          <SavedTeams
            teams={saved.data ?? []}
            devices={devices}
            workspaces={workspaces}
            pending={pending.data ?? []}
            resume={setOpen}
          />
          <TeamAccess
            teams={saved.data ?? []}
            devices={devices}
            workspaces={workspaces}
            pending={pending.data ?? []}
            add={add}
          />
          {open && (
            <Setup
              devices={devices}
              workspaces={workspaces}
              previous={typeof open === "string" ? undefined : open}
              recover={open === "recover"}
              close={() => setOpen(null)}
            />
          )}
        </Section>
      </SettingTarget>
    </>
  );
}

type Progress =
  | { stage: "edit"; error?: string }
  | { stage: "working" | "ready" | "closing"; team: TeamSetup }
  | { stage: "failed" | "cancel-failed"; team: TeamSetup; error: string };

function Setup({
  devices,
  close,
  previous,
  workspaces,
  recover,
}: {
  devices: Device[];
  close: () => void;
  previous?: DeviceTeam;
  workspaces: Workspace[];
  recover: boolean;
}) {
  const engine = useEngine();
  const workspace = useWorkspace();
  const [rooms, setRooms] = useState<Rooms>(() => (previous ? savedRooms(previous, workspaces) : {}));
  const [confirmed, setConfirmed] = useState(false);
  const [first, setFirst] = useState(previous?.first_name ?? "");
  const [second, setSecond] = useState(previous?.second_name ?? "");
  const [office, setOffice] = useState(rooms.shared?.name ?? t("Shared office"));
  const [progress, setProgress] = useState<Progress>({ stage: "edit" });
  const team = progress.stage === "edit" ? undefined : progress.team;
  const issue = previous ? null : validTeam(first, second, rooms.shared ? "shared" : office);
  const unconfirmed =
    recover &&
    (!confirmed ||
      !Object.values(rooms).some(Boolean) ||
      (rooms.first && rooms.first.id === rooms.second?.id));
  const busy = progress.stage === "working" || progress.stage === "closing";
  const now = useNow(true);
  const [cancelled, setCancelled] = useState<string[]>([]);
  useEvents((event) => {
    if (
      event.topic === "devices" &&
      event.kind === "cancelled" &&
      team?.members.some((m) => m.invite?.id === event.entity_id)
    ) {
      setCancelled((ids) => [...ids, event.entity_id]);
    }
  });
  // A device may sign out, or a second owner may cancel the invitation in another tab.
  // Never redisplay a used code just because its original expiry is still in the future.
  const active = ({ invite }: Member) =>
    Boolean(
      invite &&
      invite.expires_at > now &&
      !cancelled.includes(invite.id) &&
      !devices.some((d) => d.pairing_id === invite.id),
    );
  const expired = team?.members.some((person) => !team.joined(person, devices) && !active(person));
  const completed = team?.members.every((person) => team.joined(person, devices));

  const validCodes = team?.members.some((person) => active(person) && !team.joined(person, devices));
  const prepare = async () => {
    if (busy || issue || unconfirmed) return;
    const setup = team ?? new TeamSetup(engine, workspace, first, second, office, rooms, previous);
    setProgress({ stage: "working", team: setup });
    try {
      await setup.run();
      setProgress({ stage: "ready", team: setup });
    } catch (e) {
      const error = message(e);
      setProgress(setup.started ? { stage: "failed", team: setup, error } : { stage: "edit", error });
    }
  };
  const leave = async () => {
    if (busy) return;
    if (team && !completed && validCodes) {
      setProgress({ stage: "closing", team });
      try {
        await team.cancel(devices);
      } catch (e) {
        setProgress({ stage: "cancel-failed", team, error: message(e) });
        return;
      }
    }
    close();
  };
  return (
    <Dialog
      open
      title={t("Set up two people")}
      onOpenChange={(v) => !v && void leave()}
      about={t(
        "Each member can work in the shared space and their own personal space. Owners can read all three, including the chats.",
      )}
      actions={
        <>
          {progress.stage === "cancel-failed" && (
            <Button onClick={close}>{t("Leave codes to expire")}</Button>
          )}
          <Button
            busy={progress.stage === "closing"}
            disabled={progress.stage === "working"}
            onClick={() => void leave()}
          >
            {validCodes ? t("Cancel unused codes") : team ? t("Done") : t("Cancel")}
          </Button>
          {progress.stage !== "closing" &&
            progress.stage !== "cancel-failed" &&
            (progress.stage !== "ready" || expired) && (
              <Button
                kind="primary"
                busy={progress.stage === "working"}
                disabled={Boolean(issue || unconfirmed)}
                onClick={() => void prepare()}
              >
                {progress.stage === "failed"
                  ? t("Resume setup")
                  : progress.stage === "ready"
                    ? t("Renew expired codes")
                    : previous
                      ? t("Continue setup")
                      : recover
                        ? t("Confirm access and continue")
                        : t("Create spaces and codes")}
              </Button>
            )}
        </>
      }
    >
      <div className="space-y-4">
        {!team ? (
          <>
            {previous ? (
              <ul className="space-y-2">
                <li>
                  {t("Shared with both people")} · {rooms.shared?.name}
                </li>
                <li>
                  {first} · {rooms.first?.name}
                </li>
                <li>
                  {second} · {rooms.second?.name}
                </li>
              </ul>
            ) : (
              <>
                <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
                  <Field label={t("First person")}>
                    <Input
                      autoFocus
                      autoComplete="off"
                      maxLength={40}
                      value={first}
                      onChange={(e) => {
                        setFirst(e.target.value);
                        setConfirmed(false);
                      }}
                    />
                  </Field>
                  <Field label={t("Second person")}>
                    <Input
                      autoComplete="off"
                      maxLength={40}
                      value={second}
                      onChange={(e) => {
                        setSecond(e.target.value);
                        setConfirmed(false);
                      }}
                    />
                  </Field>
                </div>
                {recover && (
                  <SelectRooms
                    choices={workspaces}
                    rooms={rooms}
                    change={(r) => {
                      setRooms(r);
                      setConfirmed(false);
                    }}
                    first={first}
                    second={second}
                    confirmed={confirmed}
                    onConfirm={setConfirmed}
                  />
                )}
                {!rooms.shared && (
                  <Field label={t("Shared workspace")}>
                    <Input
                      autoComplete="off"
                      maxLength={40}
                      value={office}
                      onChange={(e) => setOffice(e.target.value)}
                    />
                  </Field>
                )}
              </>
            )}
            {first && second && issue && (
              <p role="alert" className="text-sm text-fail">
                {issue}
              </p>
            )}
            <p className="text-sm text-fg2">
              {previous || recover
                ? t(
                    "Missing starter chats will be created. Only people who have not joined get a new five-minute code.",
                  )
                : t(
                    "Only new workspaces are included. Both codes work once for five minutes. No messages will be sent.",
                  )}
            </p>
            <p className="text-sm text-fg2">
              {t("Cancel any unused codes for every workspace before starting.")}
            </p>
          </>
        ) : (
          <>
            <ul className="divide-y divide-line">
              {team.rooms.map((room) => (
                <li key={room.name} className="flex flex-wrap items-center justify-between gap-1 py-2">
                  <span className="min-w-0 break-words font-medium">{room.name}</span>
                  <span className="text-sm text-fg2">
                    {room.chat ? room.title : room.id ? t("Preparing chat") : t("Waiting")}
                  </span>
                </li>
              ))}
            </ul>
            {progress.stage === "working" && (
              <p role="status">{t("Checking access and preparing your team…")}</p>
            )}
            {progress.stage === "ready" && (
              <>
                {!completed && <JoinHelp />}
                <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
                  {team.members.map((person) => (
                    <Invitation
                      key={person.name}
                      member={active(person) ? person : { ...person, invite: undefined }}
                      joined={team.joined(person, devices)}
                      now={now}
                    />
                  ))}
                </div>
                {!completed && (
                  <p className="text-sm text-fg2">
                    {t(
                      "Keep this window open until both join. Closing cancels unused codes and keeps the workspaces.",
                    )}
                  </p>
                )}
              </>
            )}
            {progress.stage === "failed" && (
              <p className="text-sm text-fg2">
                {t(
                  "Resume here or reopen your saved team in Phones and computers. Cancel any unused codes first.",
                )}
              </p>
            )}
            {progress.stage === "cancel-failed" && (
              <p className="text-sm text-fg2">{t("Some unused codes may still work until they expire.")}</p>
            )}
          </>
        )}
        {"error" in progress && progress.error && (
          <p className="text-sm text-fail" role="alert">
            {progress.error}
          </p>
        )}
      </div>
    </Dialog>
  );
}

function JoinHelp() {
  const server = useCurrentServer();
  const address = new URL(server.url);
  const local = /^(localhost|127\.|\[::1\]|0\.0\.0\.0)/.test(address.hostname);
  return (
    <div className="space-y-1 text-sm text-fg2">
      <p>
        {t(
          "Send each invitation privately. On a Mac, open Join by invitation. On a phone, open the link directly.",
        )}
      </p>
      <p>
        {t(
          "Give each code only to the named person. Open {address} in a separate browser profile or on their own device and enter the code.",
          { address: address.origin },
        )}
      </p>
      {local && <p>{t("This address only works on this computer. Use separate browser profiles here.")}</p>}
    </div>
  );
}
function Invitation({ member, joined, now }: { member: Member; joined: boolean; now: number }) {
  const code = member.invite;
  return (
    <section aria-label={member.name} className="rounded-lg border border-line p-3">
      <h3 className="break-words font-medium">{member.name}</h3>
      {joined ? (
        <p role="status">{t("Connected")}</p>
      ) : code && code.expires_at > now ? (
        <>
          <div className="my-1 flex items-center gap-2">
            <code className="text-lg">{code.code}</code>
            <CopyButton text={code.code} label={t("Copy code for {name}", { name: member.name })} />
          </div>
          <TicketLink code={code} name={member.name} />
          <p className="nums text-sm text-mute">
            {t("Expires in {n}s", { n: Math.ceil((code.expires_at - now) / 1000) })}
          </p>
        </>
      ) : (
        <p>{t("This code is no longer active.")}</p>
      )}
    </section>
  );
}
function message(e: unknown) {
  return e instanceof Error ? said(e.message) : t("Could not finish setup. Try again.");
}
