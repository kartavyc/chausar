import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { InstanceExported, InstancePreview } from "@/contracts";
import { EngineError } from "@/engine";
import { InstanceTransfer } from "@/features/settings/instance-transfer";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, sendFile, download, prepare, access } = vi.hoisted(() => ({
  call: vi.fn(),
  sendFile: vi.fn(),
  download: vi.fn(),
  prepare: { mutate: vi.fn(), reset: vi.fn(), data: undefined as InstanceExported | undefined },
  access: { owner: true, supported: true, server: "source", workspace: "Print studio" },
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => prepare,
  useCall: () => call,
  useCurrentServer: () => ({ id: access.server, name: access.server }),
  useHasAll: () => access.supported,
  useWorkspace: () => ({ id: access.workspace, name: access.workspace }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => access.owner }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@/features/settings/upload", () => ({ useSendFile: () => sendFile, useDownload: () => download }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Checkbox: ({
    label,
    checked,
    onChange,
  }: {
    label: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
  }) => (
    <button role="checkbox" aria-checked={checked} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));

const review: InstancePreview = {
  seen: "checked-zip",
  agents: [
    { key: "first", name: "Proofreader", role: "Checks proofs", skills: ["check-trim"] },
    { key: "second", name: "Binder", role: "", skills: ["check-binding"] },
  ],
  skills: ["check-trim", "check-binding"],
  settings: ["browser.language = hi"],
  skipped: 1,
};

let host: Element;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  doc.defaultView = view;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", view);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  Object.assign(access, { owner: true, supported: true, server: "source", workspace: "Print studio" });
  sendFile.mockReset().mockResolvedValue("uploaded-zip");
  call.mockReset().mockResolvedValue(review);
  download.mockReset().mockResolvedValue(undefined);
  prepare.mutate.mockReset();
  prepare.reset.mockReset();
  prepare.data = undefined;
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

const render = () => act(() => root.render(<InstanceTransfer />));
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
const click = (label: string) => act(async () => void dispatch(host, button(label)!, "click", { button: 0 }));
const choose = (file = { name: "fixture.zip", size: 128 }) => {
  const input = host.find((el) => el.tagName === "INPUT")[0]!;
  const [, props] = Object.entries(input).find(([key]) => key.startsWith("__reactProps"))!;
  const onChange = (props as ComponentProps<"input">).onChange!;
  return act(async () => onChange({ target: { files: [file], value: file.name } } as never));
};

it("hides transfer until the server supports it and the device is an owner", async () => {
  access.supported = false;
  await render();
  expect(button("Choose ZIP")).toBeUndefined();
  access.supported = true;
  access.owner = false;
  await render();
  expect(button("Choose ZIP")).toBeUndefined();
  access.owner = true;
  await render();
  expect(button("Choose ZIP")).toBeDefined();
});

it("lets the owner review an export before downloading it", async () => {
  await render();
  await click("Prepare ZIP");
  expect(prepare.mutate).toHaveBeenLastCalledWith({ include_settings: false });
  await click("Include the server’s browser language");
  await click("Prepare ZIP");
  expect(prepare.mutate).toHaveBeenLastCalledWith({ include_settings: true });
  prepare.data = {
    name: "fixture.zip",
    url: "/transfer/out/fixture",
    size: 128,
    agents: 2,
    skills: 2,
    settings: ["browser.language = hi"],
    skipped: 1,
  };
  await render();
  expect(host.textContent).toContain("Settings in the ZIP · browser.language = hi");
  expect(download).not.toHaveBeenCalled();
  await click("Download ZIP");
  expect(download).toHaveBeenCalledWith("/transfer/out/fixture", "fixture.zip");
});

it("rejects oversized, empty and non-ZIP files before uploading", async () => {
  await render();
  await choose({ name: "fixture.zip", size: 8 * 1024 * 1024 + 1 });
  await choose({ name: "fixture.zip", size: 0 });
  await choose({ name: "fixture.txt", size: 128 });
  expect(sendFile).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Choose a Chausar ZIP file up to 8 MiB.");

  await choose({ name: "fixture.ZIP", size: 8 * 1024 * 1024 });
  expect(sendFile).toHaveBeenCalledTimes(1);
  expect(call).toHaveBeenCalledWith(
    "transfer.instance_preview",
    { file_id: "uploaded-zip" },
    expect.any(AbortSignal),
  );
});

it("applies only selected keys against the reviewed ZIP and reports the resulting names", async () => {
  call
    .mockResolvedValueOnce(review)
    .mockResolvedValueOnce({ agents: ["Binder 2"], skills: ["check-binding-2"], settings: [] });
  await render();
  await choose();
  expect(host.textContent).toContain("1 item was skipped.");
  expect(button("Import selection")?.getAttribute("disabled")).not.toBeNull();
  expect(button("Import the browser language")?.getAttribute("aria-checked")).toBe("false");
  await click("Binder");
  await click("Import selection");
  expect(call.mock.calls[1]).toEqual([
    "transfer.instance_apply",
    { file_id: "uploaded-zip", seen: "checked-zip", keys: ["second"], include_settings: false },
  ]);
  expect(host.textContent).toContain("Agents added · Binder 2");
  expect(host.textContent).toContain("Skills added · check-binding-2");
  expect(button("Import selection")).toBeUndefined();
});

it("permits a settings-only choice and requires a fresh preview after a conflict", async () => {
  call
    .mockResolvedValueOnce({ ...review, agents: [], skills: [] })
    .mockRejectedValueOnce(
      new EngineError({ code: "conflict", message: "The transfer changed. Choose the ZIP again." }),
    );
  await render();
  await choose();
  await click("Import the browser language");
  await click("Import selection");
  expect(call.mock.calls[1]).toEqual([
    "transfer.instance_apply",
    { file_id: "uploaded-zip", seen: "checked-zip", keys: [], include_settings: true },
  ]);
  expect(host.textContent).toContain("The transfer changed. Choose the ZIP again.");
  expect(button("Import selection")).toBeUndefined();
});

it.each(["workspace", "server"] as const)("drops a selection after changing %s", async (target) => {
  await render();
  await choose();
  await click("Binder");
  access[target] = "New destination";
  await render();
  expect(button("Import selection")).toBeUndefined();
  await choose();
  expect(button("Binder")?.getAttribute("aria-checked")).toBe("false");
});

it("does not request a preview when an upload finishes after leaving the workspace", async () => {
  const upload = Promise.withResolvers<string>();
  sendFile.mockReturnValueOnce(upload.promise);
  await render();
  await choose();
  access.workspace = "New workspace";
  await render();
  await act(() => upload.resolve("old-zip"));
  expect(call).not.toHaveBeenCalled();
  expect(button("Import selection")).toBeUndefined();
});
