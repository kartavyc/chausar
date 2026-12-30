import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AskTeam, TeamAnswer } from "@/features/inbox/team-help";
import type { Message, ThreadView } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  host: true,
  read: vi.fn(),
  write: vi.fn(),
  go: vi.fn(),
  stale: false,
  multiple: false,
}));
const room = {
  id: "team-id",
  title: "Studio",
  revision: "post-review",
  readers: [
    { device_id: "01", name: "Priya", role: "member" },
    { device_id: "02", name: "Asha", role: "viewer" },
  ],
  pending_invite: true,
};
const source = {
  thread_id: "thread",
  message_id: "arrival",
  origin: {
    channel: "discord",
    account: "Store (900)",
    connection_id: "guild",
    thread: "301/401",
    sender: "501",
  },
  group: true,
  post: "Discord · 301/401 · 501\n\nIs it ready?",
};
const view = {
  thread: { id: "thread", workspace_id: "work", state: "open", channel: "discord", group_chat: true },
  route: "route",
  reply_to: "401",
} as ThreadView;
const message = {
  workspace_id: "work",
  id: "selected",
  sender: { kind: "person", device_id: "01" },
  state: "complete",
  reply_to: "msg_help_arrival",
  parts: [{ type: "team_post", text: "Ready tomorrow." }],
} as Message;
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "work", kind: "business", state: "active" }),
  useHasAll: () => true,
  useStatus: () => ({ state: "online" }),
  useOp: () => ({ data: { host_owner: fixture.host } }),
  useAction: (op: string) =>
    op.endsWith("_preview")
      ? {
          mutate: fixture.read,
          data:
            op === "inbox.team_help_preview"
              ? {
                  ...source,
                  rooms: fixture.multiple
                    ? [
                        room,
                        {
                          ...room,
                          id: "other",
                          revision: "other-review",
                          readers: [{ device_id: "03", name: "Reena", role: "member" }],
                        },
                      ]
                    : [room],
                }
              : { ...source, room, text: "Ready tomorrow.", revision: "answer-review" },
        }
      : {
          error: fixture.stale ? { message: "Check again" } : undefined,
          mutate: (data: unknown, options: { onSuccess: (out: { id: string }) => void }) => {
            fixture.write(op, data);
            options.onSuccess({ id: op === "inbox.ask_team" ? "team-id" : "thread" });
          },
        },
}));
vi.mock("@/shell/router", () => ({ go: fixture.go }));
type Props = { children: ReactNode; onClick: () => void; disabled?: boolean };
vi.mock("@/kit", () => ({
  Button: ({ children, onClick, disabled }: Props) => (
    <button onClick={disabled ? undefined : onClick}>{children}</button>
  ),
  Field: ({ children }: Props) => <div>{children}</div>,
  Select: ({
    options,
    onChange,
  }: {
    options: { label: string; value: string }[];
    onChange: (v: string) => void;
  }) => (
    <>
      {options.map((v) => (
        <button key={v.value} onClick={() => onChange(v.value)}>
          {v.label}
        </button>
      ))}
    </>
  ),
  Dialog: ({ children }: Props) => <div>{children}</div>,
  Facts: ({ rows }: { rows: [string, ReactNode][] }) => (
    <div>
      {rows.map(([key, v]) => (
        <div key={key}>{v}</div>
      ))}
    </div>
  ),
  ErrorNote: ({ error }: { error: { message: string } }) => <p>{error.message}</p>,
}));

const before = prefs.get();
let root: Root;
let host: Element;
const render = (children: ReactNode) => act(async () => root.render(children));
async function click(label: string) {
  const button = host.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0];
  if (!button) throw new Error(label);
  await act(async () => void dispatch(host, button, "click"));
}
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.host = true;
  fixture.stale = false;
  fixture.multiple = false;
  vi.clearAllMocks();
  prefs.set({ ...before, language: "en" });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

it("shows the exact audience and customer text before posting to the selected team", async () => {
  await render(<AskTeam view={view} />);
  expect(fixture.read).not.toHaveBeenCalled();
  await click("Ask the team");
  expect(fixture.read).toHaveBeenCalledWith({ id: "thread" });
  for (const word of [
    "Store (900)",
    "301/401",
    "501",
    "Is it ready?",
    "Studio",
    "Priya",
    "Asha",
    "Viewer",
    "Open invitation",
    "Check the account and chat IDs",
    "team-id",
    "guild",
  ])
    expect(host.textContent).toContain(word);
  expect(fixture.write).not.toHaveBeenCalled();
  await click("Post to team");
  expect(fixture.write).toHaveBeenCalledExactlyOnceWith("inbox.ask_team", {
    id: "thread",
    revision: "post-review",
  });
  expect(fixture.go).toHaveBeenCalledWith("/chat/team-id");
});

it("uses only the selected reply, confirms the whole group in Hindi and opens the original Inbox conversation", async () => {
  prefs.set({ ...before, language: "hi" });
  await render(<TeamAnswer message={message} />);
  await click("ग्राहक के लिए जवाब तैयार करें");
  expect(host.textContent).toContain("इस ग्रुप के सभी लोग जवाब पढ़ सकते हैं।");
  expect(host.textContent).toContain("Ready tomorrow.");
  expect(fixture.write).not.toHaveBeenCalled();
  await click("इनबॉक्स में ड्राफ़्ट सहेजें");
  expect(fixture.write).toHaveBeenCalledExactlyOnceWith("inbox.team_reply", {
    id: "selected",
    revision: "answer-review",
  });
  expect(fixture.go).toHaveBeenCalledWith("/inbox?t=thread");
});

it("drops a stale review and hides actions for unrelated, hidden or attached text and other readers", async () => {
  await render(<TeamAnswer message={message} />);
  await click("Prepare customer reply");
  fixture.stale = true;
  await render(<TeamAnswer message={message} />);
  expect(host.textContent).toContain("Check again");
  expect(host.textContent).not.toContain("Ready tomorrow.");
  for (const m of [
    { ...message, reply_to: "ordinary" },
    { ...message, workspace_id: "other" },
    { ...message, parts: [{ type: "team_post", text: "<!--private-->" }] },
    { ...message, parts: [{ type: "team_post", text: "File", attachments: [{}] }] },
  ]) {
    await render(<TeamAnswer message={m as Message} />);
    expect(host.textContent).toBe("");
  }
  fixture.host = false;
  await render(
    <>
      <TeamAnswer message={message} />
      <AskTeam view={view} />
    </>,
  );
  expect(host.textContent).toBe("");
  expect(fixture.write).not.toHaveBeenCalled();
});

it("requires a choice between linked rooms with the same name and binds the review to its readers", async () => {
  fixture.multiple = true;
  await render(<AskTeam view={view} />);
  await click("Ask the team");
  await click("Post to team");
  expect(fixture.write).not.toHaveBeenCalled();
  await click("Studio · other");
  expect(host.textContent).toContain("Reena");
  expect(host.textContent).not.toContain("Priya");
  await click("Post to team");
  expect(fixture.write).toHaveBeenCalledExactlyOnceWith("inbox.ask_team", {
    id: "thread",
    revision: "other-review",
  });
});
