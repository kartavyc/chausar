import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Connection, Policy, WorkspacePerson } from "@/contracts";
import type { useCall } from "@/engine";
import { MailReview, MemberMailSection, useMemberMailAccess } from "@/features/permissions/member-mail";
import {
  applyMailReview,
  mailboxes,
  mailScope,
  type Review,
} from "@/features/permissions/member-mail-policy";
import { prefs } from "@/kit/prefs";

const engine = vi.hoisted(() => ({ read: vi.fn(), supported: vi.fn(), status: vi.fn() }));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "ws_print", name: "Print studio" }),
  useOp: engine.read,
  useHasAll: engine.supported,
  useStatus: engine.status,
  useCall: () => vi.fn(),
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ title, about, children, actions }: Record<string, ReactNode>) => (
    <section>
      {title}
      {about}
      {children}
      {actions}
    </section>
  ),
}));

const workspace = "ws_print";
const target = {
  device: "dev_tablet",
  name: "Proof desk",
  mailbox: "con_desk",
  address: "Desk@example.test",
};
const member: WorkspacePerson = { device_id: target.device, name: target.name, role: "member" };
const mailbox: Connection = {
  id: target.mailbox,
  label: "Proofs",
  connector: "mail",
  workspace_id: workspace,
  method: "password",
  account: { id: "desk@example.test", email: target.address, name: "Desk" },
  config: { address: "desk@example.test" },
  state: "ready",
  orphaned: false,
  scopes: [],
  created_at: 1,
  updated_at: 2,
};
const rule: Policy = {
  id: "pol_review",
  origin: "owner",
  workspace_id: workspace,
  title: "Untrusted label",
  rule: "allow",
  scope: {
    tools: ["approvals.confirm_mail"],
    connectors: ["mail"],
    effects: ["send"],
    object_ids: [target.address, target.device, target.mailbox],
  },
  limits: {},
  enabled: true,
  created_at: 1,
  updated_at: 2,
};

function fixture(overrides: Record<string, unknown> = {}) {
  const data: Record<string, unknown> = {
    "people.me": { host_owner: true, role: "owner" },
    "people.list": [member],
    "connections.list": [mailbox],
    "permissions.list": [],
    ...overrides,
  };
  const call = vi.fn(async (op: string, _input: unknown, _signal?: AbortSignal) => data[op]);
  const apply = (review: Review = { target }, signal = new AbortController().signal) =>
    applyMailReview(call as ReturnType<typeof useCall>, workspace, review, signal);
  const writes = () =>
    call.mock.calls
      .filter(([op]) => ["permissions.save", "permissions.remove"].includes(op))
      .map(([op, input]) => [op, input]);
  return { apply, writes, call };
}

afterEach(() => {
  vi.resetAllMocks();
  prefs.set((p) => ({ ...p, language: "en" }));
});

it("creates only the confirmation grant, preserving the account's exact address", async () => {
  const { apply, writes, call } = fixture();
  expect(await apply()).toBe(true);
  expect(call).toHaveBeenCalledWith("connections.list", { connector: "mail" }, expect.any(AbortSignal));
  expect(writes()).toEqual([
    [
      "permissions.save",
      {
        policy: {
          title: "Member email review",
          rule: "allow",
          scope: {
            tools: ["approvals.confirm_mail"],
            effects: ["send"],
            connectors: ["mail"],
            object_ids: ["dev_tablet", "con_desk", "Desk@example.test"],
          },
        },
      },
    ],
  ]);
});

it.each([
  ["paired owner", { "people.me": { role: "owner", host_owner: false } }],
  ["revoked member", { "people.list": [] }],
  ["viewer", { "people.list": [{ ...member, role: "viewer" }] }],
  ["renamed device", { "people.list": [{ ...member, name: "Another desk" }] }],
  ["same name on a different device", { "people.list": [{ ...member, device_id: "dev_other" }] }],
  ["same address on a different mailbox", { "connections.list": [{ ...mailbox, id: "con_peer" }] }],
  [
    "changed address",
    { "connections.list": [{ ...mailbox, account: { ...mailbox.account, email: "desk@example.test" } }] },
  ],
  ["existing grant in a different object order", { "permissions.list": [rule] }],
] as const)("rejects a stale grant after rechecking %s", async (_, changes) => {
  const { apply, writes } = fixture(changes);
  expect(await apply()).toBe(false);
  expect(writes()).toEqual([]);
});

it("excludes unrelated, assigned, orphaned, unhealthy and ambiguous senders", () => {
  const changes: Partial<Connection>[] = [
    { workspace_id: "ws_elsewhere" },
    { connector: "gmail" },
    { state: "needs_attention" },
    { orphaned: true },
    { belongs_to: { id: "client", type: "client", title: "Client" } },
    { account: null },
    { config: { address: "peer@example.test" } },
    { account: { id: "peer", name: "Peer", email: target.address } },
  ];
  expect(
    mailboxes(
      workspace,
      changes.map((change) => ({ ...mailbox, ...change })),
    ),
  ).toEqual([]);
});

it("never treats another rule as member review or removes it after replacement", async () => {
  for (const replacement of [
    { ...rule, origin: "person:dev_guest" },
    { ...rule, limits: { count_per_day: 1 } },
    { ...rule, scope: { ...rule.scope, tools: ["approvals.confirm_mail", "inbox.send"] } },
    { ...rule, scope: { ...rule.scope, object_ids: [target.device, target.mailbox] } },
    { ...rule, scope: { ...rule.scope, recipients: ["reader@example.test"] } },
  ])
    expect(mailScope(replacement)).toBeUndefined();
  for (const replacement of [
    { ...rule, updated_at: 3 },
    { ...rule, workspace_id: "ws_other" },
    { ...rule, scope: { ...rule.scope, object_ids: ["dev_peer", target.mailbox, target.address] } },
  ]) {
    const { apply, writes } = fixture({ "permissions.list": [replacement] });
    expect(await apply({ target, remove: rule })).toBe(false);
    expect(writes()).toEqual([]);
  }
});

it("removes just the reviewed policy even after its member and account disappear", async () => {
  const { apply, writes } = fixture({
    "permissions.list": [rule, { ...rule, id: "pol_peer" }],
    "people.list": [],
    "connections.list": [],
  });
  expect(await apply({ target, remove: rule })).toBe(true);
  expect(writes()).toEqual([["permissions.remove", { id: rule.id }]]);
});

it("does not save after the owner leaves or a read fails", async () => {
  const { apply, writes, call } = fixture();
  const active = new AbortController();
  const pending = apply({ target }, active.signal);
  active.abort();
  expect(await pending).toBe(false);
  call.mockRejectedValueOnce(new Error("Disconnected"));
  await expect(apply()).rejects.toThrow("Disconnected");
  expect(writes()).toEqual([]);
});

function Panel() {
  return useMemberMailAccess() ? <MemberMailSection /> : null;
}

it("keeps a disconnected grant identifiable and removable on the owner's Permissions screen", () => {
  engine.status.mockReturnValue({ state: "online" });
  engine.supported.mockReturnValue(true);
  engine.read.mockImplementation((op) => ({
    data: op === "people.me" ? { host_owner: true } : op === "permissions.list" ? [rule] : [],
  }));
  const html = renderToStaticMarkup(<Panel />);
  for (const detail of [
    target.device,
    target.mailbox,
    target.address,
    "The rule is still saved.",
    "Revoke email approvals",
  ]) {
    expect(html).toContain(detail);
  }
  expect(html).not.toContain("Review email access");
  expect(html).not.toContain(rule.title);
});

it("gates mailbox and member reads on online host ownership and engine support", () => {
  for (const [host_owner, online, supported] of [
    [false, true, true],
    [true, false, true],
    [true, true, false],
  ]) {
    engine.read.mockReturnValue({ data: { role: "owner", host_owner } });
    engine.status.mockReturnValue({ state: online ? "online" : "connecting" });
    engine.supported.mockReturnValue(supported);
    expect(renderToStaticMarkup(<Panel />)).toBe("");
  }
  expect(engine.read.mock.calls.map(([op]) => op)).toEqual(["people.me", "people.me", "people.me"]);
});

it.each([
  [
    "en",
    "Allow email approvals",
    "emails to anyone, one at a time",
    "Revoke email approvals",
    "Other permissions still apply.",
  ],
  ["hi", "ईमेल मंज़ूर करने की अनुमति दें", "किसी को भी", "ईमेल मंज़ूर करने की अनुमति हटाएँ", "बाकी अनुमतियाँ लागू रहेंगी।"],
] as const)("reviews real scope for grant and removal in %s", (language, allow, reach, revoke, other) => {
  prefs.set((p) => ({ ...p, language }));
  const dialog = (remove?: Policy) =>
    renderToStaticMarkup(<MailReview target={target} remove={remove} close={vi.fn()} refresh={vi.fn()} />);
  const add = dialog();
  const drop = dialog(rule);
  for (const html of [add, drop]) {
    for (const detail of ["Print studio", ...Object.values(target)]) expect(html).toContain(detail);
    expect(html).not.toContain(rule.title);
  }
  expect(add).toContain(allow);
  expect(add).toContain(reach);
  expect(drop).toContain(revoke);
  expect(drop).toContain(other);
});
