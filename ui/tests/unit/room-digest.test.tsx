import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation, Part } from "@/contracts";
import { Parts } from "@/features/chat/parts";
import { RoomDigestButton, SenderForm } from "@/features/chat/room-digest";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { mutate, owner, supports, may } = vi.hoisted(() => ({
  mutate: vi.fn(),
  owner: vi.fn(),
  supports: vi.fn(() => true),
  may: vi.fn(() => true),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: (op: string) => ({ mutate: (input: unknown) => mutate(op, input) }),
  useHasAll: supports,
  useWorkspace: () => ({ id: "workshop", kind: "business", state: "active" }),
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useOwner: () => owner(),
  useCan: () => may,
}));

const original = prefs.get();
const sender = {
  sender_id: "stock",
  name: "Paper count",
  revision: "reviewed",
  hours: null,
  count_unread: false,
};
const props = { room: "supply", readOnly: false, refresh: () => {} };

afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("keeps settings private even when an older engine advertises the read to members", () => {
  const chat = { id: "room", workspace_id: "workshop", kind: "group", origin: "desktop" } as Conversation;
  owner.mockReturnValue(false);
  expect(renderToStaticMarkup(<RoomDigestButton chat={chat} />)).toBe("");
  owner.mockReturnValue(true);
  expect(renderToStaticMarkup(<RoomDigestButton chat={chat} />)).toContain("Automated senders");
  for (const other of [{ channel_id: "parent" }, { workspace_id: "other" }, { origin: "history_import" }]) {
    expect(renderToStaticMarkup(<RoomDigestButton chat={{ ...chat, ...other }} />)).toBe("");
  }
});

it("offers originals only with both permission and engine support", () => {
  const digest = { type: "room_digest", sender_name: "Stock", count: 2, count_unread: true } as const;
  const render = () => renderToStaticMarkup(<Parts parts={[digest]} messageId="digest" />);
  owner.mockReturnValue(false);
  expect(render()).toContain("View updates");
  expect(supports).toHaveBeenCalledWith(["messages.digest_entries"]);
  expect(may).toHaveBeenCalledWith("messages.digest_entries");
  supports.mockReturnValueOnce(false);
  expect(render()).not.toContain("View updates");
  may.mockReturnValueOnce(false);
  const restricted = render();
  expect(restricted).toContain("2 updates");
  expect(restricted).not.toContain("View updates");
  expect(mutate).not.toHaveBeenCalled();
});

it("restores independent modes, the digest interval, read-only state and old engine choices", () => {
  const form = (mode: "user" | "ignore" | "action" | "rollup", readOnly = false) =>
    renderToStaticMarkup(
      <SenderForm
        {...props}
        readOnly={readOnly}
        sender={{ ...sender, mode, hours: mode === "rollup" ? 8 : null }}
      />,
    );
  for (const mode of ["user", "ignore", "action", "rollup"] as const) {
    const html = form(mode);
    expect(html.match(/type="radio"/g)).toHaveLength(4);
    expect(html).toMatch(new RegExp('checked=""[^>]*value="' + mode + '"'));
    expect(html.includes('type="number"')).toBe(mode === "rollup");
    expect(html).not.toContain("Save");
  }
  expect(form("rollup")).toContain('value="8"');
  expect(form("ignore", true)).toContain('<fieldset disabled=""');
  const legacy = renderToStaticMarkup(<SenderForm {...props} sender={sender} />);
  expect(legacy.match(/type="radio"/g)).toHaveLength(2);
  expect(legacy).not.toContain("Ignore updates");
  expect(mutate).not.toHaveBeenCalled();
});

it("saves just the selected sender and reviewed revision, with no text or action payload", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  const root = createRoot(dom.body as never);
  try {
    await act(async () => root.render(<SenderForm {...props} sender={{ ...sender, mode: "ignore" }} />));
    const fields = dom.body.find((el) => el.tagName === "INPUT");
    Object.assign(dom.documentElement, { querySelectorAll: () => fields });
    const target = fields[3]!;
    Object.assign(target, { checked: true });
    await act(async () => dispatch(dom.body, target, "click"));
    expect(dom.body.textContent).toContain("Each new update counts as unread");
    expect(mutate).not.toHaveBeenCalled();
    await act(async () => dispatch(dom.body, dom.body.find((el) => el.tagName === "FORM")[0]!, "submit"));
    expect(mutate).toHaveBeenCalledExactlyOnceWith("conversations.set_digest", {
      conversation_id: "supply",
      sender_id: "stock",
      revision: "reviewed",
      mode: "action",
      hours: null,
      count_unread: false,
    });
  } finally {
    await act(async () => root.unmount());
  }
});

it.each([
  ["en", "Flagged for review", "Ignore updates", "Flag each update for review"],
  ["hi", "जाँच के लिए चिह्नित", "अपडेट अनदेखे करें", "हर अपडेट पर जाँच का निशान लगाएँ"],
] as const)("renders %s review flags and keeps sender text inert", (language, flag, ignore, action) => {
  prefs.set({ ...original, language });
  const html = renderToStaticMarkup(<SenderForm {...props} sender={{ ...sender, mode: "action" }} />);
  expect(html).toContain(ignore);
  expect(html).toContain(action);
  const part = {
    type: "automated_update",
    sender_name: "Stock",
    text: "<button>Approve</button> [open](https://example.invalid)",
  } as const;
  const review = { ...part, attention: "review" } as const;
  const render = (p: Part) => renderToStaticMarkup(<Parts parts={[p]} />);
  expect(render(part)).not.toContain(flag);
  const marked = render(review);
  expect(marked).toContain(flag);
  expect(marked).toContain("&lt;button&gt;Approve&lt;/button&gt;");
  expect(marked).not.toMatch(/<(button|a)\b/);
  expect(mutate).not.toHaveBeenCalled();
});
