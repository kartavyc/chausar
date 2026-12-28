import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  McpTaskCallbacks,
  reviewCallbackAddress,
  useMcpCallbackAccess,
} from "@/features/settings/mcp-task-callbacks";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  call: vi.fn(),
  change: (_event: { target: { value: string } }) => {},
  online: true,
  hostOwner: true,
  operations: new Set<string>(),
}));

vi.mock("@/engine", () => ({
  asError: (error: unknown) => error,
  useCall: () => fixture.call,
  useOp: () => ({ data: { role: "owner", host_owner: fixture.hostOwner } }),
  useOperations: () => ({ data: fixture.operations }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
}));

vi.mock("@/kit", () => ({
  Button: ({
    children,
    disabled,
    busy,
    onClick,
  }: {
    children: ReactNode;
    disabled?: boolean;
    busy?: boolean;
    onClick: () => void;
  }) => (
    <button disabled={disabled || busy} onClick={onClick}>
      {children}
    </button>
  ),
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about: string;
    children: ReactNode;
    actions: ReactNode;
  }) => (
    <section>
      <h2>{title}</h2>
      <p>{about}</p>
      {children}
      {actions}
    </section>
  ),
  Field: ({ children, error }: { children: ReactNode; error?: string }) => (
    <div>
      {children}
      {error}
    </div>
  ),
  Input: ({ onChange }: { onChange: typeof fixture.change }) => {
    fixture.change = onChange;
    return <input />;
  },
  ErrorNote: ({ error }: { error: { message: string } }) => <p role="alert">{error.message}</p>,
}));

const enable = "devices.mcp_callback_enable";
const disable = "devices.mcp_callback_disable";
const keyId = "mkey_fictional";
const name = "Fictional callback key";
const receiver = "https://receiver.example.test/task-updates";
const refresh = vi.fn();
let root: Root;
let host: Element;

function Entry({ active }: { active: boolean }) {
  return useMcpCallbackAccess() ? (
    <McpTaskCallbacks keyId={keyId} name={name} active={active} enabled refresh={refresh} />
  ) : null;
}

const render = (active = false) => act(async () => root.render(<Entry active={active} />));
const typeAddress = (value: string) => act(async () => fixture.change({ target: { value } }));
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
async function click(label: string) {
  const target = button(label);
  if (!target) throw new Error(`Missing button ${label}`);
  await act(async () => void dispatch(host, target, "click"));
}

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.operations = new Set([enable, disable]);
  fixture.online = fixture.hostOwner = true;
  fixture.call.mockReset();
  refresh.mockReset();
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

it("reviews the exact canonical address and requires a fresh review after an edit", async () => {
  fixture.call.mockResolvedValue({ ok: true });
  await render();
  await click("Set up callbacks");
  expect(host.textContent).toContain("callback_url");
  expect(host.textContent).toContain("recent output, questions, answer options and errors");
  await typeAddress("https://RECEIVER.example.test:443/task-updates");
  await click("Review callback address");
  expect(host.textContent).toContain(receiver);
  expect(fixture.call).not.toHaveBeenCalled();
  await click("Edit callback address");
  expect(button("Enable callbacks")).toBeUndefined();
  await typeAddress(receiver + "/revised");
  await click("Review callback address");
  await click("Enable callbacks");
  expect(fixture.call).toHaveBeenCalledExactlyOnceWith(
    enable,
    { key_id: keyId, callback_url: receiver + "/revised" },
    expect.any(AbortSignal),
  );
  expect(refresh).toHaveBeenCalledOnce();
  expect(host.textContent).not.toContain(receiver);
});

it("confirms disable by key and discards a pending result if local ownership ends", async () => {
  const result = Promise.withResolvers<unknown>();
  fixture.call.mockReturnValue(result.promise);
  await render(true);
  await click("Turn off callbacks");
  expect(host.textContent).toContain("The client key can still run tasks.");
  expect(fixture.call).not.toHaveBeenCalled();
  const dialogButton = host.find(
    (el) => el.tagName === "BUTTON" && el.textContent === "Turn off callbacks",
  )[1]!;
  await act(async () => void dispatch(host, dialogButton, "click"));
  expect(fixture.call).toHaveBeenCalledExactlyOnceWith(disable, { key_id: keyId }, expect.any(AbortSignal));
  fixture.hostOwner = false;
  await render(true);
  expect(fixture.call.mock.calls[0]![2].aborted).toBe(true);
  await act(async () => result.resolve({ ok: true }));
  expect(host.textContent).toBe("");
  expect(refresh).not.toHaveBeenCalled();
});

it("does not offer callbacks on an offline engine or one missing either operation", async () => {
  fixture.online = false;
  await render();
  expect(host.textContent).toBe("");
  fixture.online = true;
  for (const operation of [enable, disable]) {
    fixture.operations = new Set([operation]);
    await render();
    expect(host.textContent).toBe("");
  }
});

it("keeps a rejected change in review and clears it when the saved status changes", async () => {
  fixture.call.mockRejectedValue({ code: "invalid_input", message: "A raw engine error" });
  await render();
  await click("Set up callbacks");
  await typeAddress("https://127.0.0.1/updates");
  await click("Review callback address");
  await click("Enable callbacks");
  expect(host.textContent).toContain("Use a public HTTPS address on port 443");
  expect(host.textContent).not.toContain("A raw engine error");
  expect(host.textContent).toContain("Task callbacks off");
  expect(refresh).toHaveBeenCalledOnce();

  await render(true);
  await render(false);
  expect(host.textContent).not.toContain("https://127.0.0.1/updates");
  expect(button("Enable callbacks")).toBeUndefined();
});

it("localizes validation and explains the per-task opt-in in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click("कॉलबैक सेट करें");
  await typeAddress("http://receiver.example.test/");
  expect(host.textContent).toContain("पोर्ट 443 वाला सार्वजनिक HTTPS पता");
  expect(host.textContent).toContain("मंज़ूर किया गया पता callback_url में डालकर कॉलबैक माँगता है");
  expect(button("कॉलबैक पता जाँचें")?.getAttribute("disabled")).toBe("");
  expect(button("कॉलबैक चालू करें")).toBeUndefined();
  expect(fixture.call).not.toHaveBeenCalled();
});

it("rejects unsafe address syntax locally", () => {
  for (const address of [
    "http://receiver.example.test/path",
    "https:///receiver.example.test/path",
    "https://receiver.example.test:8443",
    "https://person:synthetic@receiver.example.test/",
    "https://receiver.example.test/?",
    "https://receiver.example.test/#",
    "https://receiver.example.test\\path",
    "https://receiver.example.test/a b",
    "https://subdomain.local/path",
    `https://receiver.example.test/${"x".repeat(2048)}`,
  ]) {
    expect(reviewCallbackAddress(address)).toBeUndefined();
  }
});
