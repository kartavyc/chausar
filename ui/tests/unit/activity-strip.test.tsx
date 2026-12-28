import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ActivityStrip } from "@/features/settings/activity-strip";
import { dispatch, Document, type Element } from "./fake-dom";

const access = vi.hoisted(() => ({ local: true }));
vi.mock("@/shell/desktop-menu", () => ({ useLocalMacOwner: () => access.local }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@/i18n", () => ({ language: () => "en", t: (value: string) => value }));
vi.mock("@/kit", () => ({
  isMac: true,
  Switch: ({ checked, onChange }: { checked: boolean; onChange: (value: boolean) => void }) => (
    <button role="switch" aria-checked={checked} onClick={() => onChange(!checked)} />
  ),
  Segmented: ({
    value,
    options,
    onChange,
  }: {
    value: string;
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) => (
    <div role="radiogroup">
      {options.map((option) => (
        <button
          key={option.value}
          role="radio"
          aria-checked={value === option.value}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  ),
}));

type Args = {
  server: string;
  hindi: boolean;
  request?: { kind: string; size?: string; expected?: string | boolean; enabled?: boolean };
  enabled?: boolean;
  expected?: boolean;
};
const invoke = vi.fn<(name: string, args: Args) => Promise<unknown>>();
const server = "http://127.0.0.1:4690";
let root: Root;
let host: Element;
let nativeChange: (() => void) | undefined;

beforeEach(() => {
  const doc = new Document();
  const win = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    __CHAUSAR__: { url: server },
    __TAURI__: {
      core: { invoke },
      event: {
        listen: async (_name: string, handler: () => void) => {
          nativeChange = handler;
          return () => {
            nativeChange = undefined;
          };
        },
      },
    },
  });
  doc.defaultView = win;
  vi.stubGlobal("window", win);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as never);
  access.local = true;
  invoke.mockReset();
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

const render = () => act(async () => root.render(<ActivityStrip />));
const switchButton = () => host.find((node) => node.getAttribute("role") === "switch")[0]!;
const sizeButton = (label: string) =>
  host.find((node) => node.getAttribute("role") === "radio" && node.textContent === label)[0]!;
const click = (button: Element) => act(async () => void dispatch(host, button, "click", { button: 0 }));

it("writes just the chosen size and reads the saved choice after native hide", async () => {
  let preference = { enabled: false, size: "standard" };
  invoke.mockImplementation(async (_name, { request }) => {
    if (request?.kind === "set_size") preference = { ...preference, size: request.size! };
    if (request?.kind === "set_enabled") preference = { ...preference, enabled: request.enabled! };
    return preference;
  });
  await render();
  await click(sizeButton("Large"));
  expect(invoke).toHaveBeenLastCalledWith("activity_strip", {
    server,
    hindi: false,
    request: { kind: "set_size", size: "large", expected: "standard" },
  });
  expect(switchButton().getAttribute("aria-checked")).toBe("false");
  expect(sizeButton("Large").getAttribute("aria-checked")).toBe("true");

  await click(switchButton());
  expect(switchButton().getAttribute("aria-checked")).toBe("true");
  preference = { ...preference, enabled: false };
  await act(async () => nativeChange?.());
  expect(switchButton().getAttribute("aria-checked")).toBe("false");
  expect(sizeButton("Large").getAttribute("aria-checked")).toBe("true");
});

it("reads back the native choice after a stale or failed change", async () => {
  let preference = { enabled: true, size: "standard" };
  let error = "changed";
  invoke.mockImplementation(async (_name, { request }) => {
    if (request?.kind === "set_size") throw error;
    return preference;
  });
  await render();
  preference = { ...preference, size: "compact" };
  await click(sizeButton("Large"));
  expect(host.textContent).toContain("It may have changed in another window.");
  expect(sizeButton("Compact").getAttribute("aria-checked")).toBe("true");
  expect(sizeButton("Large").getAttribute("aria-checked")).toBe("false");
  error = "save";
  await click(sizeButton("Large"));
  expect(host.textContent).toContain("Could not save the activity strip setting on this Mac.");
  expect(sizeButton("Compact").getAttribute("aria-checked")).toBe("true");
});

it("keeps the switch usable with older shells and hides the whole setting outside local ownership", async () => {
  invoke.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await render();
  expect(sizeButton("Standard")).toBeUndefined();
  await click(switchButton());
  expect(invoke).toHaveBeenLastCalledWith("activity_strip", {
    server,
    hindi: false,
    enabled: true,
    expected: false,
  });
  expect(switchButton().getAttribute("aria-checked")).toBe("true");

  access.local = false;
  await render();
  expect(switchButton()).toBeUndefined();
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(invoke).toHaveBeenCalledTimes(2);
});
