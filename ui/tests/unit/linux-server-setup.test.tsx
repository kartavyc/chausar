import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { servers } from "@/engine/servers";
import { ComputerPicker } from "@/features/agents/computer-picker";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { go } = vi.hoisted(() => ({ go: vi.fn() }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Switch: () => null,
  Dialog: ({
    title,
    about,
    children,
    actions,
    onOpenChange,
  }: {
    title: string;
    about?: ReactNode;
    children: ReactNode;
    actions: ReactNode;
    onOpenChange: (open: boolean) => void;
  }) => (
    <div role="dialog" aria-label={title}>
      <button onClick={() => onOpenChange(false)}>Close dialog</button>
      {about}
      {children}
      {actions}
    </div>
  ),
}));

const local = {
  id: "127.0.0.1:4680",
  url: "http://127.0.0.1:4680",
  name: "This computer",
  token: "fixture-local",
};
const remote = "http://127.0.0.1:4690";
const request = vi.fn<typeof fetch>();
const clipboard = vi.fn<(text: string) => Promise<void>>();
const writeStorage = vi.fn();
let root: ReturnType<typeof createRoot>;
let host: ReturnType<Document["createElement"]>;

beforeEach(() => {
  const page = new Document();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    location: { origin: "http://tauri.localhost" },
    __CHAUSAR__: local,
  });
  page.defaultView = view;
  request.mockReset();
  clipboard.mockReset().mockResolvedValue(undefined);
  go.mockReset();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => (key === "chausar.desktop.privateOnly" ? "on" : null),
    setItem: writeStorage,
  });
  vi.stubGlobal("navigator", { clipboard: { writeText: clipboard } });
  vi.stubGlobal("fetch", request);
  prefs.set((p) => ({ ...p, language: "en" }));
  servers.set({ servers: [local], current: local.id });
  writeStorage.mockClear();
  host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

const render = async (children?: ReactNode) => {
  await act(() =>
    root.render(
      <ComputerPicker name={local.name} local busy={false}>
        {children}
      </ComputerPicker>,
    ),
  );
};
const click = async (name: string) => {
  const button = host.find(
    (e) => e.tagName === "BUTTON" && (e.getAttribute("aria-label") || e.textContent) === name,
  )[0];
  expect(button, name).toBeDefined();
  await act(() => dispatch(host, button!, "click", { button: 0 }));
};

it("guides a first setup and copies only fixed instructions without contacting any server", async () => {
  await render();
  await click("Add a computer");
  await click("Set up a Linux server");
  expect(host.ownerDocument.activeElement.textContent).toBe("Before you start");
  expect(host.textContent).toContain("systemd, curl and an x86_64 or arm64 processor");
  expect(host.textContent).toContain("playbooks/");
  expect(host.textContent).toContain("--ui or --binary");
  expect(host.textContent).toContain(`${remote}/pair#code=`);
  expect(host.textContent).toContain("Owner computer is this desktop’s device name");
  expect(host.find((e) => ["INPUT", "TEXTAREA"].includes(e.tagName))).toHaveLength(0);
  expect(clipboard).not.toHaveBeenCalled();
  await click("Copy Preview install");
  await click("Copy Open SSH tunnel");
  await click("Copy Check health through the tunnel");
  expect(clipboard.mock.calls.flat()).toEqual([
    "chausar deploy your-user@server.example --dry-run",
    "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:4690:127.0.0.1:4680 your-user@server.example",
    "curl --noproxy 127.0.0.1 -fsS --max-time 5 http://127.0.0.1:4690/health",
  ]);
  expect(host.textContent).toContain("Copied");
  clipboard.mockRejectedValueOnce(new Error("clipboard unavailable"));
  await click("Copy Install Chausar");
  expect(host.textContent).toContain("Select the command and copy it manually.");
  await click("Back");
  expect(host.ownerDocument.activeElement.textContent).toBe("Set up a Linux server");
  await click("Close dialog");
  expect(host.find((e) => e.getAttribute("role") === "dialog")).toHaveLength(0);
  expect(request).not.toHaveBeenCalled();
  expect(writeStorage).not.toHaveBeenCalled();
  expect(go).not.toHaveBeenCalled();
});

it("hands off to the ordinary join review before redeeming an owner code", async () => {
  await render(<p>Saved computer</p>);
  await click("This computer · All computers");
  expect(host.textContent).toContain("Saved computer");
  await click("Set up a Linux server");
  await click("Join by invitation");
  expect(host.textContent).toContain("One-time invitation link");
  expect(request).not.toHaveBeenCalled();
  const link = host.find((e) => e.tagName === "INPUT")[0]!;
  const props = Object.entries(link).find(([key]) =>
    key.startsWith("__reactProps"),
  )?.[1] as ComponentProps<"input">;
  const ticket = `${remote}/pair#code=ABCD-1234`;
  const revision = "a".repeat(64);
  await act(() => props.onChange!({ target: { value: ticket } } as never));
  request.mockResolvedValueOnce(
    Response.json({
      ok: {
        role: "owner",
        rooms: [],
        every: true,
        expires_at: Date.now() + 60_000,
        name: "Owner computer",
        revision,
      },
    }),
  );
  await click("Review invitation");
  expect(host.textContent).toContain("full administrative access");
  expect(host.textContent).toContain("All current and future workspaces");
  expect(request.mock.calls.map(([url]) => url)).toEqual([`${remote}/api/pair/preview`]);
  expect(servers.get()).toEqual({ servers: [local], current: local.id });
  expect(writeStorage).not.toHaveBeenCalled();
  expect(go).not.toHaveBeenCalled();
  request.mockResolvedValueOnce(Response.json({ ok: { role: "owner", token: "fixture-remote" } }));
  await click("Join server");
  expect(request.mock.calls.map(([url]) => url)).toEqual([
    `${remote}/api/pair/preview`,
    `${remote}/api/pair`,
  ]);
  expect(JSON.parse(String(request.mock.calls[1]![1]!.body))).toMatchObject({ revision });
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat", { replace: true });
  expect(servers.get().servers[0]).toEqual(local);
  expect(servers.get().current).toBe("127.0.0.1:4690");
  expect(String(writeStorage.mock.calls.at(-1)?.[1])).not.toContain("ABCD-1234");
  expect(clipboard).not.toHaveBeenCalled();
});

it("shows the guide in Hindi with the same commands", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click("कंप्यूटर जोड़ें");
  await click("Linux सर्वर सेट अप करें");
  expect(host.textContent).toContain("अगर सेवा की जाँच विफल हो");
  expect(host.textContent).toContain("नया कोड लें या नाम जाँचें");
  await click("इंस्टॉल के चरण देखें कॉपी करें");
  expect(clipboard).toHaveBeenCalledExactlyOnceWith("chausar deploy your-user@server.example --dry-run");
});
