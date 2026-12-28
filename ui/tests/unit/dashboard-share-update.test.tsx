import { act, useCallback, useState, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ShareUpdate } from "@/features/dashboards/share-update";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const world = vi.hoisted(() => ({
  preview: vi.fn(),
  update: vi.fn(),
  close: vi.fn(),
  toast: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useAction: (op: string, opts: { onSuccess?: () => void }) => {
    const [data, show] = useState<unknown>();
    const [error, fail] = useState<unknown>();
    const preview = useCallback((input: unknown) => show(world.preview(input)), []);
    return {
      data,
      error,
      reset: () => fail(undefined),
      mutate:
        op === "dashboards.update_link_preview"
          ? preview
          : (input: unknown) => {
              if (op !== "dashboards.update_link") throw Error(op);
              const error = world.update(input);
              if (error) fail(error);
              else opts.onSuccess?.();
            },
    };
  },
}));
vi.mock("@/features/dashboards/records", () => ({ liveTables: () => false }));
vi.mock("@/kit", () => ({
  full: String,
  useNow: () => 100,
  toast: world.toast,
  Waiting: () => null,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Button: ({ children, disabled, onClick }: ComponentProps<"button">) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Checkbox: ({
    label,
    checked,
    onChange,
  }: {
    label: string;
    checked: boolean;
    onChange: (v: boolean) => void;
  }) => (
    <button data-checked={checked} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));

let root: Root;
let host: Element;
const render = (version = 1, until?: number) =>
  act(async () =>
    root.render(
      <ShareUpdate
        d={{
          id: "board",
          version,
          published: true,
          protected_until: until,
          title: "Desk",
          pages: [],
          created_by: "owner",
          created_at: 1,
          updated_at: 1,
        }}
        onClose={world.close}
      />,
    ),
  );

function button(name: string) {
  const found = host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
  if (!found) throw Error(host.textContent);
  return found;
}
const click = (name: string) => act(async () => void dispatch(host, button(name), "click"));

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  vi.resetAllMocks();
});
afterEach(async () => {
  prefs.set((p) => ({ ...p, language: "en" }));
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("freezes every preview, requires review and discards consent after a conflict", async () => {
  const first = { version: 1, created_at: 10, expires_at: null, content: "first", html: "<p>Monday</p>" };
  world.preview
    .mockReturnValueOnce(first)
    .mockReturnValue({ ...first, content: "next", html: "<p>Tuesday</p>" });
  world.update.mockReturnValueOnce({ code: "conflict", get: () => undefined });
  await render();
  expect(host.textContent).toContain("Anyone with this link");
  expect(host.find((e) => e.tagName === "IFRAME")[0]?.getAttribute("sandbox")).toBe("");
  const update = "Update shared copy";
  const check = "I reviewed every page for these readers";
  expect(button(update).attributes.has("disabled")).toBe(true);
  await click(check);
  await render();
  expect(world.preview).toHaveBeenCalledTimes(1);
  await click(update);
  expect(world.update).toHaveBeenCalledWith({ id: "board", content: "first" });
  expect(world.close).not.toHaveBeenCalled();
  expect(host.textContent).toContain("The dashboard or link changed");
  await click("Look again");
  expect(button(update).attributes.has("disabled")).toBe(true);
  await click(check);
  await click(update);
  expect(world.update).toHaveBeenLastCalledWith({ id: "board", content: "next" });
  expect(world.close).toHaveBeenCalledOnce();
});

it("explains unchanged passcode access in Hindi and blocks a stale revision", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  world.preview.mockReturnValue({
    version: 1,
    created_at: 10,
    expires_at: 230,
    html: "<p>आज</p>",
    content: "first",
  });
  await render(1, 230);
  expect(host.textContent).toContain("वही लिंक और पासकोड चाहिए। पहुँच 230");
  await click("मैंने इन पाठकों के लिए हर पेज देख लिया है");
  expect(button("साझा कॉपी अपडेट करें").attributes.has("disabled")).toBe(false);
  await render(2, 230);
  expect(host.textContent).toContain("डैशबोर्ड या लिंक बदल गया है");
  expect(host.textContent).not.toContain("साझा कॉपी अपडेट करें");
  expect(world.update).not.toHaveBeenCalled();
});
