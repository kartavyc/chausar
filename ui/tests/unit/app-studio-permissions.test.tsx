import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { File } from "@/contracts";
import { InteractiveLink } from "@/features/app-studio/interactive-link";
import { STARTERS } from "@/features/app-studio/starters";
import { DesktopPages } from "@/features/dashboards/desktop-pages";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({ call: vi.fn(), invoke: vi.fn(), generation: "first" }));
const file = {
  workspace_id: "shop",
  path: "App Studio/orders/app.json",
  id: "app",
  version: 3,
  state: "live",
  sha256: "new",
} as File;
const meta = { ...file, id: "project", path: "App Studio/orders/project.json" };
const local = { id: "local", url: "http://127.0.0.1", platform: "desktop" };
vi.mock("@/engine", () => ({
  useCall: () => state.call,
  useEvents: () => {},
  useCurrentServer: () => local,
  useEngine: () => ({ call: state.call }),
  useWorkspace: () => ({ id: file.workspace_id }),
  useHasAll: () => true,
  useOp: (op: string, input: { path?: string }) => ({
    data:
      op === "workspaces.list"
        ? []
        : op === "people.me"
          ? { host_owner: true }
          : input.path === meta.path
            ? meta
            : file,
  }),
}));
vi.mock("@tanstack/react-query", () => ({
  useQuery: ({ queryKey }: { queryKey: unknown[] }) => ({
    data:
      queryKey[0] === "app-studio"
        ? [{ app_id: file.id, generation: state.generation, version: 1, sha256: "old", expires_at: 123 }]
        : { current: true, version: 2, ask: false, notify: true },
    refetch: async () => {},
  }),
}));
vi.mock("@/features/app-studio/preview", () => ({ AppPreview: () => null }));
vi.mock("@/kit", () => ({
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Section: "div",
  Waiting: () => null,
  full: () => "",
  toast: vi.fn(),
  Button: ({ disabled, children, onClick }: ComponentProps<"button">) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Choices: ({
    value,
    options,
    onChange,
  }: {
    value?: string;
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map((item) => (
      <button key={item.value} aria-pressed={value === item.value} onClick={() => onChange(item.value)}>
        {item.label}
      </button>
    )),
  Checkbox: ({
    label,
    checked,
    disabled,
    onChange,
  }: {
    label: string;
    checked: boolean;
    disabled: boolean;
    onChange: (next: boolean) => void;
  }) => (
    <button disabled={disabled} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));

let root: Root;
let host: Element;
function button(label: string) {
  const found = host.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0];
  if (!found) throw Error(host.textContent);
  return found;
}
const click = (label: string) => act(async () => void dispatch(host, button(label), "click"));
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      document,
      HTMLIFrameElement: class {},
      __CHAUSAR__: local,
      __TAURI__: { core: { invoke: state.invoke } },
    }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  state.call.mockReset();
  state.invoke.mockReset();
  state.generation = "first";
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

it("requires each added control again after cancellation and disables a replaced link", async () => {
  const order = STARTERS[0]!.create("Order");
  state.call.mockResolvedValue({
    page: order,
    content: "review",
    expires_at: 123,
    previous_version: 1,
    generation: "first",
    added_controls: ["boxes_counter", "rush_toggle"],
  });
  const render = () =>
    act(async () => root.render(<InteractiveLink app={file} metadata={meta} blocked={null} />));
  await render();
  const inspect = "Review interactive version 3";
  const privacy = "I reviewed this page for private information and want to share it.";
  const count = "Change the count in “Order boxes” from 0 to 50";
  const toggle = "Turn “Same-day rush” on or off";
  const disabled = () => button("Update interactive link").attributes.has("disabled");
  await click(inspect);
  await click(privacy);
  await click(count);
  expect(disabled()).toBe(true);
  await click(toggle);
  expect(disabled()).toBe(false);
  await click("Cancel");
  await click(inspect);
  await click(privacy);
  await click(toggle);
  expect(disabled()).toBe(true);
  await click(count);
  state.generation = "replacement";
  await render();
  expect(disabled()).toBe(true);
  expect(host.textContent).toContain("The app or its link changed");
  expect(state.call).toHaveBeenCalledTimes(2);
  await click("Cancel");
  state.generation = "first";
  await render();
  await click(inspect);
  await click(privacy);
  await click(toggle);
  await click(count);
  await click("Update interactive link");
  expect(state.call).toHaveBeenLastCalledWith(
    "app_studio.publish",
    expect.objectContaining({
      content: "review",
      approved_controls: ["boxes_counter", "rush_toggle"],
    }),
  );
});

it("shows separate saved decisions in Hindi and revokes just the selected installed copy", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const target = { id: "d", page: "orders", version: 2 };
  state.invoke
    .mockResolvedValueOnce(true)
    .mockResolvedValueOnce([
      { id: "first", workspace: "shop", current: true, title: "Orders 1" },
      { id: "second", workspace: "shop", current: true, title: "Orders 2" },
    ])
    .mockResolvedValueOnce({ removed: true });
  await act(async () =>
    root.render(<DesktopPages workspace="shop" selection={{ title: "Orders", target }} labeled />),
  );
  const buttons = () => host.find((e) => e.tagName === "BUTTON");
  await click("पेज के डेस्कटॉप शॉर्टकट");
  const revoke = buttons().filter((b) => b.textContent === t("Revoke"));
  expect(revoke).toHaveLength(2);
  await act(async () => void dispatch(host, revoke[1]!, "click"));
  expect(host.textContent).toContain("एआई से सवाल पूछने की अनुमति नहीं है");
  expect(host.textContent).toContain("जवाब की सूचना की अनुमति है");
  await click("शॉर्टकट की पहुँच हटाएँ");
  expect(state.invoke).toHaveBeenLastCalledWith("desktop_page_manage", {
    request: { kind: "revoke", id: "second", workspace: "shop", target },
  });
  expect(host.textContent).toContain("Orders 1");
  expect(host.textContent).not.toContain("Orders 2");
});

it("reviews both new abilities, drops cancelled and stale choices, then saves one permission", async () => {
  const target = { id: "d", page: "orders", version: 3 };
  const copy = { id: "first", workspace: "shop", current: false, title: "Orders 1" };
  const review = {
    title: "<b>Orders</b>",
    from: 2,
    seen: "old",
    available: true,
    ask: false,
    notify: false,
    audience: { agent: "Ira", chat: "Packing", group: true },
  };
  state.invoke
    .mockResolvedValueOnce(true)
    .mockResolvedValueOnce([copy])
    .mockResolvedValueOnce(review)
    .mockResolvedValueOnce(review)
    .mockRejectedValueOnce("stale")
    .mockResolvedValueOnce({ ...review, seen: "fresh" })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce([{ ...copy, current: true }]);
  await act(async () =>
    root.render(<DesktopPages workspace="shop" selection={{ title: "Orders", target }} labeled />),
  );
  await click("Desktop page launchers");
  await click("Review update");
  expect(host.textContent).toContain("From version 2 to version 3");
  expect(host.textContent).toContain("Everyone there may see");
  expect(host.textContent).toContain("<b>Orders</b>");
  const disabled = () => button("Update launcher").attributes.has("disabled");
  expect(disabled()).toBe(true);
  await click("Allow questions");
  expect(disabled()).toBe(true);
  await click("Cancel");
  await click("Review update");
  await click("Block notifications");
  expect(disabled()).toBe(true);
  await click("Allow questions");
  expect(disabled()).toBe(false);
  await click("Update launcher");
  expect(host.textContent).toContain("review the launcher again");
  await click("Review update");
  expect(disabled()).toBe(true);
  await click("Block questions");
  await click("Allow notifications");
  await click("Update launcher");
  expect(state.invoke).toHaveBeenNthCalledWith(7, "desktop_page_manage", {
    request: {
      workspace: "shop",
      target,
      kind: "update",
      id: "first",
      choices: { seen: "fresh", ask: false, notify: true },
    },
  });
  expect(host.textContent).toContain("Launcher updated");
  expect(host.textContent).toContain("Open launcher");
});

it("lets a Hindi reader withdraw existing questions without agreeing to new notifications", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const target = { id: "d", page: "orders", version: 2 };
  const copy = { id: "first", workspace: "shop", current: true, title: "Orders 1" };
  state.invoke
    .mockResolvedValueOnce(true)
    .mockResolvedValueOnce([copy])
    .mockResolvedValueOnce({
      title: "Orders",
      from: 2,
      seen: "current",
      ask: true,
      notify: false,
      available: true,
    })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce([copy]);
  await act(async () =>
    root.render(<DesktopPages workspace="shop" selection={{ title: "Orders", target }} labeled />),
  );
  await click("पेज के डेस्कटॉप शॉर्टकट");
  await click(t("Review access"));
  expect(host.textContent).toContain("पहले से अनुमति है · एआई से सवाल");
  expect(button("सवाल पूछने दें").getAttribute("aria-pressed")).toBe("true");
  await click("सवाल पूछने से रोकें");
  expect(button("शॉर्टकट अपडेट करें").attributes.has("disabled")).toBe(true);
  await click("सूचनाएँ रोकें");
  await click("शॉर्टकट अपडेट करें");
  expect(state.invoke).toHaveBeenNthCalledWith(4, "desktop_page_manage", {
    request: {
      workspace: "shop",
      target,
      kind: "update",
      id: "first",
      choices: { seen: "current", ask: false, notify: false },
    },
  });
});
