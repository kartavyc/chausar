import type { Device, DeviceTeam, DeviceTeamCreate, Pairing, TeamRoom, Workspace } from "@/contracts";
import type { Engine } from "@/engine";
import { t } from "@/i18n";

type Client = Pick<Engine, "call"> & Partial<Pick<Engine, "link">>;
const minutes = 5;
const clean = (name: string) => name.normalize("NFKC").replace(/\s+/gu, " ").trim();
const key = (name: string) => clean(name).toLowerCase();

export function validTeam(first: string, second: string, office: string) {
  const names = [first, second, office].map(clean);
  if (names.some((n) => !n)) return t("Enter both names and a shared workspace name.");
  if (names.some((n) => n.length > 40 || /[\p{Cc}\p{Cf}]/u.test(n)))
    return t("Use up to 40 visible characters per name.");
  if (key(first) === key(second)) return t("Choose two different names.");
  if ([first, second].some((n) => key(personal(clean(n))) === key(office)))
    return t("Use a different name for the shared workspace.");
  return null;
}
const personal = (name: string) => t("{name} · Personal", { name });

type Room = { name: string; title: string; id?: string; chat?: string };
export type Member = { name: string; room: Room; invite?: Pairing };
export type Rooms = { shared?: Workspace; first?: Workspace; second?: Workspace };

export function sameAccess(actual: string[] | null | undefined, shared: string, personal: string) {
  return actual?.length === 2 && actual.includes(shared) && actual.includes(personal);
}

function request(room: Room): TeamRoom {
  return { name: room.name, existing_id: room.id };
}

/** Only the engine retains the team and exact workspace IDs. Credentials are shown once
 * in this dialog. A later visit can issue another code but never reconstruct a lost one. */
export class TeamSetup {
  readonly shared: Room;
  readonly members: [Member, Member];
  private readonly id: string;
  private readonly client: Client;
  private readonly source: string;
  private readonly creation: DeviceTeamCreate;
  private saved: boolean;
  private attempted = false;
  constructor(
    client: Client,
    source: Workspace,
    first: string,
    second: string,
    office: string,
    rooms: Rooms = {},
    saved?: DeviceTeam,
  ) {
    this.client = client;
    this.source = source.id;
    this.saved = Boolean(saved);
    this.id = saved?.id ?? crypto.getRandomValues(new Uint32Array(4)).join("-");
    this.shared = { name: rooms.shared?.name ?? clean(office), title: t("Team chat"), id: rooms.shared?.id };
    const person = (name: string, room?: Workspace): Member => ({
      name,
      room: {
        name: room?.name ?? personal(name),
        title: t("{name}’s notes", { name }),
        id: room?.id,
      },
    });
    this.members = [person(clean(first), rooms.first), person(clean(second), rooms.second)];
    this.creation = {
      id: this.id,
      shared: request(this.shared),
      first_name: this.members[0].name,
      first: request(this.members[0].room),
      second_name: this.members[1].name,
      second: request(this.members[1].room),
      confirm_existing: this.rooms.some((room) => room.id !== undefined),
    };
    if (saved) this.attach(saved);
  }
  get rooms() {
    return [this.shared, ...this.members.map((m) => m.room)];
  }
  get started() {
    return this.saved || this.attempted;
  }
  joined(person: Member, devices: Device[]) {
    const shared = this.shared.id;
    const own = person.room.id;
    return Boolean(
      shared &&
      own &&
      devices.some(
        (d) =>
          d.team_room === own &&
          (!person.invite || d.pairing_id === person.invite.id) &&
          d.role === "member" &&
          !d.revoked_at &&
          sameAccess(d.workspaces, shared, own),
      ),
    );
  }
  private attach(saved: DeviceTeam) {
    if (
      saved.id !== this.id ||
      this.members[0].name !== saved.first_name ||
      this.members[1].name !== saved.second_name
    )
      throw new Error(t("A workspace changed during setup. Check the workspaces before continuing."));
    this.shared.id = saved.shared_id;
    this.members[0].room.id = saved.first_id;
    this.members[1].room.id = saved.second_id;
    this.saved = true;
  }
  private async create() {
    if (this.saved) return;
    // A missing reply is ambiguous. Look up our attempt, never adopt a matching title.
    if (this.attempted) {
      const existing = (await this.client.call("devices.teams", {})).find((team) => team.id === this.id);
      if (existing) return this.attach(existing);
    }
    this.attempted = true;
    try {
      this.attach(await this.client.call("devices.team_create", this.creation, { workspace: this.source }));
    } catch (e) {
      this.attempted = (e as { code?: string }).code === "uncertain";
      throw e;
    }
  }
  private async prepareChats() {
    const spaces = await this.client.call("workspaces.list", {});
    for (const room of this.rooms) {
      const workspace = room.id;
      const known = spaces.find((w) => w.id === workspace);
      if (!workspace || known?.state !== "active" || room.name !== known.name)
        throw new Error(t("A workspace changed during setup. Check the workspaces before continuing."));
      if (room.chat) continue;
      const found = await this.client.call(
        "conversations.team_chat",
        { team_id: this.id, personal: room !== this.shared },
        { workspace },
      );
      if (found.ambiguous)
        throw Error(
          t("Several starter chats match. Check the chats in {name} before continuing.", { name: room.name }),
        );
      if (found.archived)
        throw Error(t("Restore the archived starter chat in {name} before continuing.", { name: room.name }));
      const origin = "team-setup:" + this.id;
      const kind = room === this.shared ? "group" : "direct";
      const chat = found.id
        ? await this.client.call("conversations.get", { id: found.id }, { workspace })
        : await this.client.call("conversations.create", { title: room.title, kind, origin }, { workspace });
      room.chat = chat.id;
      room.title = chat.title;
    }
  }
  private async issue(person: Member, devices: Device[]) {
    const shared = this.shared.id;
    const own = person.room.id;
    if (!shared || !own || shared === own) throw new Error(t("Check the workspaces before making codes."));
    if (this.joined(person, devices)) return;
    if (person.invite) {
      const pending = await this.client.call("devices.pairings", {});
      if (pending.some((p) => p.id === person.invite?.id)) return;
      person.invite = undefined;
      if (this.joined(person, await this.client.call("devices.list", {}))) return;
    }
    const invitation = await this.client.call("devices.pair_start", {
      team_id: this.id,
      origin: this.client.link?.url,
      name: person.name,
      role: "member",
      minutes,
      every: false,
      workspaces: [shared, own],
    });
    if (invitation.role !== "member" || !sameAccess(invitation.workspaces, shared, own)) {
      await this.client.call("devices.pair_cancel", { id: invitation.id });
      throw new Error(t("Chausar could not verify who would have access. No code was shared."));
    }
    person.invite = invitation;
  }
  async run() {
    const prepare = async () => {
      await this.create();
      await this.prepareChats();
      const devices = await this.client.call("devices.list", {});
      for (const member of this.members) await this.issue(member, devices);
    };
    if (navigator.locks) await navigator.locks.request("chausar-team-setup", prepare);
    else await prepare();
  }
  async cancel(devices: Device[]) {
    // A racing join on one code must not leave the other invitation open.
    const results = await Promise.allSettled(
      this.members.map(async (person) => {
        if (!person.invite || this.joined(person, devices)) return;
        await this.client.call("devices.pair_cancel", { id: person.invite.id });
        person.invite = undefined;
      }),
    );
    for (const result of results) if (result.status === "rejected") throw result.reason;
  }
}
