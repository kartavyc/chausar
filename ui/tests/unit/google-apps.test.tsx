import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Connection, ConnectorCard } from "@/contracts";
import ConnectorPanel from "@/features/connections/connector-panel";
import { googleGrant, googleIdentities } from "@/features/connections/google-access";
import { GoogleApps } from "@/features/settings/google-apps";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  connections: [] as unknown[],
  card: null as unknown,
  open: vi.fn(),
  act: vi.fn(),
}));

vi.mock("@/engine", () => ({
  asError: (e: unknown) => e,
  useAction: (op: string) => ({ isPending: false, mutate: (input: unknown) => state.act(op, input) }),
  useCall: () => () => Promise.reject(new Error("no calls expected")),
  useCurrentServer: () => ({ url: "http://127.0.0.1:4690", token: "t" }),
  useWorkspace: () => ({ id: "ws-1" }),
  useOp: (op: string, input: { id?: string }) => {
    const data =
      op === "connections.list"
        ? state.connections
        : op === "connections.get"
          ? (state.connections as { id: string }[]).find((c) => c.id === input.id)
          : op === "connectors.list"
            ? { connectors: [state.card], recommendations: [] }
            : undefined;
    return { data, error: null, isPending: false, refetch: () => {} };
  },
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go: vi.fn(),
}));
vi.mock("@/shell/panel", () => ({
  openPanel: state.open,
  closePanel: () => {},
  Panel: ({ children }: { children: React.ReactNode }) => children,
}));
vi.mock("@/features/connections/app-mark", () => ({ AppMark: () => null }));
vi.mock("@/features/connections/browser-connect", () => ({ BrowserConnect: () => null }));
vi.mock("@/features/connections/gmail-sync", () => ({ GmailSync: () => null }));
vi.mock("@/features/connections/belongs", () => ({ Belongs: () => null }));

const auth = "https://www.googleapis.com/auth/";
const account = (
  id: string,
  connector: string,
  email: string | null,
  extra: Partial<Connection> = {},
): Connection => ({
  id,
  workspace_id: "ws-1",
  connector,
  label: id,
  method: "oauth",
  state: "ready",
  account: email ? { id: email, name: email, email } : null,
  scopes: [],
  config: {},
  orphaned: false,
  created_at: 1,
  updated_at: 1,
  ...extra,
});

let root: Root;
let host: Element;

beforeEach(() => {
  const doc = new Document();
  const win = {
    document: doc,
    location: { pathname: "/settings", search: "" },
    HTMLIFrameElement: class {},
    addEventListener() {},
    removeEventListener() {},
  };
  doc.defaultView = win;
  vi.stubGlobal("window", win);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.createElement("div");
  root = createRoot(host as never);
  state.open.mockClear();
  state.act.mockClear();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

const render = (node: React.ReactNode) => act(async () => root.render(node));
const rows = (label: string) =>
  host
    .find((e) => e.tagName === "UL" && e.attributes.get("aria-label") === label)[0]!
    .find((e) => e.tagName === "LI")
    .map((e) => e.textContent);
const buttons = () => host.find((e) => e.tagName === "BUTTON");
const press = (button: Element) => act(async () => void dispatch(host, button, "click", { button: 0 }));

describe("Google permission", () => {
  it("counts only what Google granted", () => {
    const signedIn = ["openid", auth + "userinfo.email"];
    expect(googleGrant("gmail", [])).toBe("unknown");
    expect(googleGrant("gmail", signedIn)).toBe("none");
    expect(googleGrant("gmail", [...signedIn, auth + "gmail.modify"])).toBe("full");
    expect(googleGrant("sheets", [auth + "gmail.modify"])).toBe("none");
    expect(googleGrant("gcal", [auth + "calendar.readonly"])).toBe("partial");
    expect(googleGrant("gcal", [auth + "calendar.events"])).toBe("partial");
    expect(googleGrant("gcal", [auth + "calendar.events", auth + "calendar.readonly"])).toBe("full");
  });

  it("groups apps by who signed in and leaves unfinished sign-ins with nobody", () => {
    const { identities, unfinished } = googleIdentities([
      account("a", "gmail", "Asha@example.test"),
      account("b", "gcal", "asha@example.test"),
      account("c", "sheets", "ravi@example.test"),
      account("d", "sheets", null, { state: "signing_in" }),
      account("e", "gmail", "gone@example.test", { state: "removed" }),
      account("f", "outlook", "asha@example.test"),
    ]);
    expect(identities.map((p) => [p.key, p.connections.map((c) => c.id)])).toEqual([
      ["asha@example.test", ["a", "b"]],
      ["ravi@example.test", ["c"]],
    ]);
    expect(unfinished.map((c) => c.id)).toEqual(["d"]);
  });
});

describe("Google apps in Settings", () => {
  it("shows each person's apps without calling an unticked permission connected", async () => {
    state.connections = [
      account("a", "gmail", "asha@example.test", { scopes: ["openid"] }),
      account("b", "gcal", "asha@example.test", {
        scopes: [auth + "calendar.events", auth + "calendar.readonly"],
      }),
      account("c", "sheets", "ravi@example.test", { state: "expired", scopes: [auth + "spreadsheets"] }),
    ];
    await render(<GoogleApps />);
    const asha = rows("asha@example.test");
    expect(asha[0]).toContain("Permission not granted");
    expect(asha[0]).not.toContain("Permission granted");
    expect(asha[1]).toContain("Permission granted");
    expect(asha[2]).toContain("Not connected");
    const ravi = rows("ravi@example.test");
    expect(ravi[0]).toContain("Not connected");
    expect(ravi[2]).toContain("Expired");
    expect(ravi[2]).not.toContain("Permission granted");

    // A row only opens the app's own panel. Nothing signs in, checks or disconnects from here.
    await press(buttons()[0]!);
    expect(state.open).toHaveBeenCalledWith("connector", "gmail");
    expect(state.act).not.toHaveBeenCalled();
  });

  it("does not guess when nothing was recorded, or offer a client's account as usable", async () => {
    state.connections = [
      account("a", "gmail", "asha@example.test"),
      account("b", "sheets", "asha@example.test", { scopes: [auth + "spreadsheets"], orphaned: true }),
    ];
    await render(<GoogleApps />);
    const asha = rows("asha@example.test");
    expect(asha[0]).toContain("Permission not confirmed");
    expect(asha[2]).toContain("Not in use");
    expect(asha[2]).not.toContain("Permission granted");
  });

  it("offers each app before any sign-in, without repeating an unfinished one, in Hindi", async () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    state.connections = [account("d", "gmail", null, { state: "signing_in" })];
    await render(<GoogleApps />);
    expect(rows("अधूरे साइन इन")).toEqual([expect.stringContaining("सेटअप अधूरा है")]);
    expect(rows("Google ऐप").map((r) => r.replace(/नहीं जुड़ा$/, ""))).toEqual([
      "Google Calendar",
      "Google Sheets",
    ]);
  });
});

describe("a Google account on its connection panel", () => {
  const card = {
    id: "gmail",
    name: "Gmail",
    enables: "Mail",
    sign_in: ["oauth"],
    needs_account: true,
    cost: "Free",
    setup: [],
    scopes: [],
    verbs: [],
    priced: false,
    verification: "documented",
    connections: [{ id: "a", label: "a", state: "ready", orphaned: false }],
  } as unknown as ConnectorCard;
  const button = (name: string) => buttons().find((b) => b.textContent === name);

  it("offers to sign in again when the permission was left out", async () => {
    state.card = card;
    state.connections = [
      account("a", "gmail", "asha@example.test", {
        scopes: ["openid"],
        last_ok_at: 1,
        removal_review: "review-a",
      }),
    ];
    await render(<ConnectorPanel id="gmail" />);
    expect(host.textContent).toContain("Permission not granted");
    expect(host.textContent).not.toContain("Ready");
    expect(host.textContent).not.toContain("Last worked");
    expect(state.act).not.toHaveBeenCalled();
    await press(button("Sign in again")!);
    expect(state.act).toHaveBeenCalledWith("connections.repair", { id: "a" });
    await press(button("Disconnect")!);
    expect(state.act).toHaveBeenLastCalledWith("connections.remove", { id: "a", review: "review-a" });
  });

  it("leaves a granted account as it was", async () => {
    state.card = card;
    state.connections = [account("a", "gmail", "asha@example.test", { scopes: [auth + "gmail.modify"] })];
    await render(<ConnectorPanel id="gmail" />);
    expect(host.textContent).toContain("Ready");
    expect(button("Sign in again")).toBeUndefined();
  });
});
