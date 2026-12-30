import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { InstanceExported, InstancePreview } from "@/contracts";
import { EngineError } from "@/engine";
import { prefs } from "@/kit/prefs";
import { InstanceTransfer } from "@/features/settings/instance-transfer";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, sendFile, download, access } = vi.hoisted(() => ({
  call: vi.fn(),
  sendFile: vi.fn(),
  download: vi.fn(),
  access: { owner: true, supported: true, guidance: true, server: "source", workspace: "Print studio" },
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOperations: () => ({
    data: new Map([
      [
        "transfer.instance_export",
        {
          input_schema: {
            properties: access.guidance
              ? { include_guidance: { type: "boolean" }, include_routines: { type: "boolean" } }
              : {},
          },
        },
      ],
    ]),
  }),
  useCall: () => call,
  useCurrentServer: () => ({ id: access.server, name: access.server }),
  useHasAll: () => access.supported,
  useWorkspace: () => ({ id: access.workspace, name: access.workspace }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => access.owner }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@/features/settings/instance-transfer-files", () => ({
  maxZipSize: 8 * 1024 * 1024,
  useInstanceTransferFiles: () => ({ upload: sendFile, download }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Checkbox: ({
    label,
    checked,
    disabled,
    onChange,
  }: {
    label: string;
    checked: boolean;
    disabled?: boolean;
    onChange: (checked: boolean) => void;
  }) => (
    <button role="checkbox" disabled={disabled} aria-checked={checked} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));

const originalPrefs = prefs.get();
const guidance = { instructions: "Keep <notes> literal.\nदो बार जाँचें।", personality: "Use short paragraphs." };
const exportChoice = "Include server instructions and reply style";
const importChoice = "Import instructions and reply style for the whole server";
const archive: InstanceExported = {
  name: "fixture.zip",
  url: "/transfer/out/fixture",
  size: 128,
  agents: 2,
  skills: 2,
  settings: ["browser.language = hi"],
  skipped: 1,
};
const plain = { business: null, description: "", instructions: "", personality: "" };
const review: InstancePreview = {
  guidance_blocked: false,
  seen: "checked-zip",
  agents: [
    { ...plain, key: "first", name: "Proofreader", role: "Checks proofs", skills: ["check-trim"] },
    { ...plain, key: "second", name: "Binder", role: "", skills: ["check-binding"] },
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
  Object.assign(access, {
    owner: true,
    supported: true,
    guidance: true,
    server: "source",
    workspace: "Print studio",
  });
  sendFile.mockReset().mockResolvedValue("uploaded-zip");
  call.mockReset().mockResolvedValue(review);
  download.mockReset().mockResolvedValue(undefined);
  prefs.set({ ...originalPrefs, language: "en" });
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
  prefs.set(originalPrefs);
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

it("keeps language-only exports compatible with older servers", async () => {
  access.guidance = false;
  call.mockResolvedValue(archive);
  await render();
  expect(button(exportChoice)).toBeUndefined();
  expect(button("Include recurring agent routines")).toBeUndefined();
  await click("Prepare ZIP");
  expect(call.mock.calls[0]?.[1]).toEqual({ include_settings: false });
  await click("Include the server’s browser language");
  expect(button("Download ZIP")).toBeUndefined();
  await click("Prepare ZIP");
  expect(call.mock.calls[1]?.[1]).toEqual({ include_settings: true });
  expect(host.textContent).toContain("Settings in the ZIP · browser.language = hi");
  expect(download).not.toHaveBeenCalled();
  await click("Download ZIP");
  expect(download).toHaveBeenCalledWith("/transfer/out/fixture", "fixture.zip", 128, expect.any(AbortSignal));
});

it("shows only the prepared server text, drops it on changes and explains omissions", async () => {
  call
    .mockResolvedValueOnce({ ...archive, settings: [], server_guidance: guidance })
    .mockResolvedValue(archive);
  await render();
  expect(button(exportChoice)?.getAttribute("aria-checked")).toBe("false");
  await click(exportChoice);
  expect(host.textContent).toContain("Anyone with the ZIP can read this text.");
  await click("Prepare ZIP");
  expect(call.mock.calls[0]?.[1]).toEqual({ include_settings: false, include_guidance: true });
  expect(host.textContent).toContain(guidance.instructions);
  expect(host.textContent).toContain(guidance.personality);
  expect(download).not.toHaveBeenCalled();
  await click("Include the server’s browser language");
  expect(host.textContent).not.toContain(guidance.instructions);
  expect(button("Download ZIP")).toBeUndefined();
  await click("Prepare ZIP");
  expect(host.textContent).toContain("Server instructions and reply style were left out.");
});

it("drops a pending export and its private preview when owner access ends", async () => {
  const pending = Promise.withResolvers<InstanceExported>();
  call.mockReturnValueOnce(pending.promise);
  await render();
  await click(exportChoice);
  await click("Prepare ZIP");
  access.owner = false;
  await render();
  expect(call.mock.calls[0]?.[2].aborted).toBe(true);
  await act(() => pending.resolve({ ...archive, server_guidance: guidance }));
  access.owner = true;
  await render();
  expect(button(exportChoice)?.getAttribute("aria-checked")).toBe("false");
  expect(button("Download ZIP")).toBeUndefined();
  expect(host.textContent).not.toContain(guidance.instructions);
});

it("requires separate consent for the exact incoming text and clears it on a new file", async () => {
  const incoming = { ...review, agents: [], skills: [], server_guidance: guidance };
  call
    .mockResolvedValueOnce(incoming)
    .mockResolvedValueOnce(incoming)
    .mockResolvedValueOnce({ agents: [], skills: [], settings: ["agents.server_guidance"] });
  await render();
  await choose();
  expect(host.textContent).toContain(guidance.instructions);
  expect(host.textContent).toContain(guidance.personality);
  expect(host.textContent).toContain("AI providers may receive this text");
  expect(button(importChoice)?.getAttribute("aria-checked")).toBe("false");
  await click(importChoice);
  await choose();
  expect(button(importChoice)?.getAttribute("aria-checked")).toBe("false");
  expect(button("Import selection")?.getAttribute("disabled")).not.toBeNull();
  await click(importChoice);
  await click("Import selection");
  expect(call.mock.calls[2]).toEqual([
    "transfer.instance_apply",
    {
      file_id: "uploaded-zip",
      seen: "checked-zip",
      keys: [],
      include_settings: false,
      include_guidance: true,
    },
    expect.any(AbortSignal),
  ]);
  expect(host.textContent).toContain("Settings added · Server instructions and style");
  expect(host.textContent).not.toContain(guidance.instructions);
});

it("shows the Hindi review and keeps existing server text even when guidance is the only item", async () => {
  prefs.set({ ...originalPrefs, language: "hi" });
  const incoming = { ...review, agents: [], skills: [], settings: [], server_guidance: guidance };
  call.mockResolvedValueOnce(incoming).mockResolvedValueOnce({ ...incoming, guidance_blocked: true });
  await render();
  expect(button("सर्वर के निर्देश और जवाब देने की शैली शामिल करें")).toBeDefined();
  await choose();
  expect(host.textContent).toContain("सर्वर पर जवाब देने की शैली");
  expect(host.textContent).toContain(guidance.instructions);
  expect(host.textContent).toContain("AI प्रदाताओं को यह पाठ मिल सकता है");
  const label = "पूरे सर्वर के लिए निर्देश और जवाब देने की शैली आयात करें";
  await click(label);
  expect(button("चुनी हुई चीज़ें आयात करें")?.getAttribute("disabled")).toBeNull();
  await choose();
  expect(button(label)).toBeUndefined();
  expect(host.textContent).toContain("यहाँ का पाठ नहीं बदलेगा।");
  expect(button("चुनी हुई चीज़ें आयात करें")?.getAttribute("disabled")).not.toBeNull();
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
    expect.any(AbortSignal),
  ]);
  expect(host.textContent).toContain("Agents added · Binder 2");
  expect(host.textContent).toContain("Skills added · check-binding-2");
  expect(button("Import selection")).toBeUndefined();
});

it("permits a settings-only choice and requires a fresh preview after a conflict", async () => {
  call
    .mockResolvedValueOnce({ ...review, agents: [], skills: [], server_guidance: guidance })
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
    expect.any(AbortSignal),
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
  expect(sendFile.mock.calls[0]?.[1].aborted).toBe(true);
  await act(() => upload.resolve("old-zip"));
  expect(call).not.toHaveBeenCalled();
  expect(button("Import selection")).toBeUndefined();
});

it("drops a pending download on a server change", async () => {
  const pending = Promise.withResolvers<void>();
  download.mockReturnValueOnce(pending.promise);
  call.mockResolvedValueOnce(archive);
  await render();
  await click("Prepare ZIP");
  await click("Download ZIP");
  access.server = "Another server";
  await render();
  expect(download.mock.calls[0]?.[3].aborted).toBe(true);
  await act(() => pending.resolve());
  expect(host.textContent).not.toContain("Download started.");
});

it("drops an outstanding import result when owner access ends", async () => {
  const pending = Promise.withResolvers<{ agents: string[]; skills: string[]; settings: string[] }>();
  call.mockResolvedValueOnce(review).mockReturnValueOnce(pending.promise);
  await render();
  await choose();
  await click("Binder");
  await click("Import selection");
  access.owner = false;
  await render();
  expect(call.mock.calls[1]?.[2].aborted).toBe(true);
  await act(() => pending.resolve({ agents: ["Binder"], skills: [], settings: [] }));
  access.owner = true;
  await render();
  expect(host.textContent).not.toContain("Agents added");
});

const weekly = {
  key: "routine-0",
  agent_key: "linen",
  agent_name: "Finisher",
  business: "Kavya textiles",
  title: "Thursday trim",
  prompt: "Measure <linen>.\nकपड़ा मापें।",
  schedule: { cron: "15 9 * * 4", timezone: "Asia/Kolkata" },
  quiet: true,
};
const twins: InstancePreview = {
  ...review,
  agents: [
    {
      ...plain,
      key: "linen",
      name: "Finisher",
      role: "Textile lead",
      business: "Kavya textiles",
      instructions: "Measure linen.",
      skills: ["stock-count"],
    },
    {
      ...plain,
      key: "uniform",
      name: "Finisher",
      role: "Textile lead",
      business: "Kavya uniforms",
      instructions: "Count uniforms.",
      skills: ["stock-count"],
    },
  ],
  skipped_routines: 1,
  routines: [
    weekly,
    { ...weekly, key: "routine-1", title: "Second review", schedule: { every: "1w", timezone: "UTC" } },
  ],
};

it("opts in at export, reviews the actual prompts and discards the ZIP when the choice changes", async () => {
  call.mockResolvedValueOnce({ ...archive, skipped_routines: 1, routines: [weekly] });
  await render();
  const include = "Include recurring agent routines";
  expect(button(include)?.getAttribute("aria-checked")).toBe("false");
  await click(include);
  await click("Prepare ZIP");
  expect(call.mock.calls[0]?.[1]).toEqual({ include_settings: false, include_routines: true });
  for (const text of [
    "1 routine was left out.",
    "Kavya textiles",
    "Thursday trim",
    "Ask Finisher",
    "Thursday at 09:15",
    "Asia/Kolkata",
    weekly.prompt,
    "Only report when there is an update.",
  ]) {
    expect(host.textContent).toContain(text);
  }
  await click(include);
  expect(host.textContent).not.toContain(weekly.prompt);
  expect(button("Download ZIP")).toBeUndefined();
});

it("shows both source businesses and instructions and imports only separately selected routines", async () => {
  call
    .mockResolvedValueOnce(twins)
    .mockResolvedValueOnce({ agents: ["Finisher 2"], skills: [], settings: [], routines: ["Thursday trim"] });
  await render();
  await choose();
  const agent = "Finisher · Textile lead · Kavya textiles";
  const routine = "Import paused routine · Thursday trim";
  expect(button(agent)?.getAttribute("aria-checked")).toBe("false");
  expect(button("Finisher · Textile lead · Kavya uniforms")).toBeDefined();
  expect(button(routine)?.getAttribute("disabled")).not.toBeNull();
  for (const text of ["Measure linen.", "Count uniforms.", weekly.prompt, "15 9 * * 4", "Every week", "UTC"])
    expect(host.textContent).toContain(text);
  await click(agent);
  expect(button(routine)?.getAttribute("aria-checked")).toBe("false");
  expect(button(routine)?.getAttribute("disabled")).toBeNull();
  await click(routine);
  await click(agent);
  await click(agent);
  expect(button(routine)?.getAttribute("aria-checked")).toBe("false");
  await click(routine);
  await click("Import selection");
  expect(call.mock.calls[1]?.[1]).toEqual({
    file_id: "uploaded-zip",
    seen: "checked-zip",
    keys: ["linen"],
    routine_keys: ["routine-0"],
    include_settings: false,
  });
  expect(host.textContent).toContain("Paused routines added · Thursday trim");
  expect(host.textContent).not.toContain(weekly.prompt);
});

it("explains skipped, paused and optional work in Hindi and resets every choice on a new file", async () => {
  prefs.set({ ...originalPrefs, language: "hi" });
  call.mockResolvedValue(twins);
  await render();
  await choose();
  expect(host.textContent).toContain("मूल व्यवसाय · Kavya textiles");
  expect(host.textContent).toContain("एजेंट के निर्देश");
  expect(host.textContent).toContain("1 नियमित काम छोड़ दिया गया।");
  expect(host.textContent).toContain("आपके चालू करने पर ही चलते हैं");
  expect(host.textContent).toContain(weekly.prompt);
  const label = "रुका हुआ नियमित काम आयात करें · Thursday trim";
  await click("Finisher · Textile lead · Kavya textiles");
  await click(label);
  expect(button(label)?.getAttribute("aria-checked")).toBe("true");
  await choose();
  expect(button(label)?.getAttribute("aria-checked")).toBe("false");
  expect(button(label)?.getAttribute("disabled")).not.toBeNull();
});
