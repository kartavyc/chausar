import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { AppGuide, LocalAccount, WebAccount } from "@/features/market/app-catalog";
import { AppLocalSetup, AppProgramReview } from "@/features/market/app-program-review";
import { AppReview } from "@/features/market/app-review";
import { prefs } from "@/kit/prefs";
import { serviceMcpGuides, serviceProgram } from "@/features/market/app-service-routes";
import { services } from "@/features/market/app-services-index";
import { dispatch, Document } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  call: vi.fn(),
  policy: { data: null } as {
    data: { allow_personal_integrations: boolean } | null;
    isPending?: boolean;
    error?: boolean;
  },
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "here", name: "Sample studio" }),
  useEngine: () => ({}),
  useOp: (op: string) => (op === "devices.team_integration_policy" ? fixture.policy : {}),
  useHas: () => true,
  useCall: () => fixture.call,
  useAction: () => ({ mutate: fixture.call }),
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children }: { children: React.ReactNode }) => children,
}));

const web = serviceMcpGuides([]).filter((g) => g.web);
const programs = services.flatMap((service) => {
  const program = serviceProgram(service);
  return program ? [{ service, program }] : [];
});
function review(guide: AppGuide, accounts: WebAccount[] = [], account?: string) {
  return renderToStaticMarkup(
    <AppReview
      target={{ url: guide.url, guide, account }}
      accounts={accounts}
      refreshing={false}
      refresh={fixture.call}
      close={fixture.call}
    />,
  );
}
function reviewProgram(entry: (typeof programs)[number], accounts: LocalAccount[] = [], account?: string) {
  return renderToStaticMarkup(
    <AppProgramReview
      service={entry.service}
      program={entry.program}
      accounts={accounts}
      account={account}
      refreshing={false}
      refresh={fixture.call}
      close={fixture.call}
    />,
  );
}

afterEach(() => {
  prefs.set({ ...prefs.get(), language: "en" });
  fixture.policy = { data: null };
  expect(fixture.call).not.toHaveBeenCalled();
  fixture.call.mockReset();
  vi.unstubAllGlobals();
});

it("offers a reviewed add for all new web routes in a personal workspace without contacting the service", () => {
  expect(web).toHaveLength(231);
  for (const guide of web) {
    const html = review(guide);
    expect(html, guide.name).toContain(guide.url);
    expect(html).toContain("Sample studio");
    expect(html).toContain("Add to workspace");
    expect(html).not.toMatch(/>Sign in<|>Check tools<|<img |<a /);
    if (guide.login) expect(html).toContain("sign in through your browser");
    if (guide.web?.fields.length && !guide.login) {
      expect(html.match(/type="password"/g)).toHaveLength(guide.web.fields.length);
    }
    if (guide.web?.fields.length && guide.login) expect(html).toContain("Access key");
  }
});

it("withholds secrets and add controls during a pending, failed or restrictive policy read", () => {
  const guide = web.find((g) => g.name === "Render")!;
  for (const policy of [
    { data: null, isPending: true },
    { data: null, error: true },
    { data: { allow_personal_integrations: false } },
  ]) {
    fixture.policy = policy;
    expect(review(guide)).not.toMatch(/Add to workspace|type="password"/);
  }
  expect(review(guide)).toContain("Personal integrations are switched off");
});

it("requires an explicit choice for the same address even when only one saved account matches", () => {
  const guide = web.find((g) => g.name === "Canva")!;
  const account = {
    id: "acc_fixture",
    workspace_id: "here",
    title: "Design team",
    transport: { kind: "http", url: guide.url + "/" },
  } as WebAccount;
  const html = review(guide, [account]);
  expect(html).toContain("Choose an account");
  expect(html).not.toMatch(/Add to workspace|>Sign in<|>Check tools</);
  expect(review(guide, [{ ...account, transport: { kind: "http", url: guide.url + "/other" } }])).toContain(
    "Add to workspace",
  );
});

it("never offers a non-EU account as the EU login, including after a saved address changes", () => {
  const eu = web.find((g) => g.name === "Customer.io EU")!;
  const outside = web.find((g) => g.name === "Customer.io")!;
  const renamed = {
    id: "account",
    workspace_id: "here",
    title: eu.name,
    transport: { kind: "http", url: outside.url },
  } as WebAccount;
  const html = review(eu, [renamed]);
  expect(html).toContain(eu.url);
  expect(html).toContain("Add to workspace");
  expect(html).not.toContain(outside.url);
  expect(html).not.toContain("Choose an account");
  const changed = review(eu, [renamed], renamed.id);
  expect(changed).toContain("The account changed");
  expect(changed).not.toMatch(/Add to workspace|>Sign in<|>Check tools</);
});

it("keeps client registration, missing headers and stale accounts out of tool checks", () => {
  const saved = (guide: AppGuide) =>
    ({
      id: "selected",
      name: "studio",
      created_at: 1,
      updated_at: 1,
      tools: [],
      workspace_id: "here",
      title: "Studio",
      origin: "import:plugin",
      enabled: true,
      state: "added",
      signed_in: false,
      own_client: false,
      transport: { kind: "http", url: guide.url, headers: {} },
    }) as WebAccount;
  const drive = web.find((g) => g.name === "Google Drive")!;
  const account = saved(drive);
  const pending = review(drive, [account], account.id);
  expect(pending).toContain("Use an app I registered");
  expect(pending).not.toMatch(/>Sign in<|>Check tools</);
  expect(review(drive, [{ ...account, own_client: true }], account.id)).toContain(">Sign in<");
  const replacement = review(drive, [{ ...account, id: "replaced" }], account.id);
  expect(replacement).toContain("The account changed");
  expect(replacement).not.toMatch(/>Sign in<|>Check tools<|Add to workspace/);
  const high = web.find((g) => g.name === "HighLevel")!;
  const partial = saved(high);
  partial.transport.headers = { Authorization: "" };
  expect(review(high, [partial], partial.id)).not.toContain(">Check tools<");
  partial.transport.headers.locationId = "";
  expect(review(high, [partial], partial.id)).toContain(">Check tools<");
  for (const change of [
    { workspace_id: "elsewhere" },
    { state: "removed" as const },
    { restricted: true },
    { offered: { assigned: false, current: true } },
    { offered: { assigned: true, current: false } },
  ]) {
    expect(review(high, [{ ...partial, ...change }], partial.id)).not.toContain(">Check tools<");
  }
  const packaged = { ...partial, origin: "market:mcp/example" };
  expect(review(high, [packaged], partial.id)).not.toContain("Remove from workspace");
  const installed = review(high, [{ ...packaged, removal_review: "review-for-this-account" }], partial.id);
  expect(installed).toContain("review the package first");
  expect(installed).not.toContain("Remove from workspace");
});

it("offers reviewed local program setup for all 8 catalog programs without downloading or running anything", () => {
  expect(programs).toHaveLength(8);
  for (const entry of programs) {
    const html = reviewProgram(entry);
    const { program, service } = entry;
    expect(html, service.name).not.toMatch(/npx|value="-y|~\//);
    expect(html, service.name).toContain("Enter the full path to an installed program.");
    if (program.packageName) expect(html).toContain(program.packageName);
    expect(html, service.name).toContain("Sample studio");
    expect(html, service.name).toContain("runs on this computer with your own access");
    expect(html, service.name).toContain("without downloading or running it");
    expect(html, service.name).toContain("Add program");
    expect(html, service.name).not.toMatch(/>Check tools<|<img |<a /);
    expect(html.match(/type="password"/g) ?? [], service.name).toHaveLength(program.fields.length);
    for (const field of program.fields) expect(html, service.name).toContain(field.env);
    for (const [key, value] of Object.entries(program.env)) {
      expect(html, service.name).toContain(`${key}=${value}`);
    }
  }
  const paper = programs.find((p) => p.service.name === "Paper")!;
  expect(reviewProgram(paper)).toContain('value="mcp"');
  const apple = programs.find((p) => p.service.name === "Apple apps")!;
  expect(reviewProgram(apple)).toContain("Works on Mac only");
  expect(reviewProgram(apple)).toContain("macOS Automation permission");
  prefs.set({ ...prefs.get(), language: "hi" });
  for (const entry of programs) {
    const html = reviewProgram(entry);
    expect(html).toContain("इंस्टॉल किए हुए प्रोग्राम का पूरा पता लिखें।");
    expect(html).toContain("प्रोग्राम जोड़ें");
    expect(html).toContain("टेक्स्ट की JSON सूची");
    expect(html).not.toMatch(/>टूल जाँचें<|npx|value="-y/);
  }
});

it("withholds local program setup and secrets during pending, failed or restrictive team policy", () => {
  const obsidian = programs.find((p) => p.service.name === "Obsidian")!;
  for (const policy of [
    { data: null, isPending: true },
    { data: null, error: true },
    { data: { allow_personal_integrations: false } },
  ]) {
    fixture.policy = policy;
    expect(reviewProgram(obsidian)).not.toMatch(/Add program|type="password"/);
  }
  expect(reviewProgram(obsidian)).toContain("Personal integrations are switched off");
});

it("requires an explicit choice for saved local programs and guards missing keys, handover and stale records", () => {
  const obsidian = programs.find((p) => p.service.name === "Obsidian")!;
  const saved = {
    id: "mcp_local_1",
    workspace_id: "here",
    title: "Vault helper",
    name: "obsidian",
    origin: "import:service-obsidian",
    enabled: true,
    state: "added",
    signed_in: false,
    own_client: false,
    tools: [],
    created_at: 1,
    updated_at: 1,
    transport: {
      kind: "stdio",
      command: "/Tools/Notes server",
      args: ["--vault", "two words"],
      cwd: null,
      env: { OBSIDIAN_BASE_URL: "", OBSIDIAN_API_KEY: "" },
    },
  } as LocalAccount;
  const pick = reviewProgram(obsidian, [saved]);
  expect(pick).toContain("Choose a saved program");
  expect(pick).not.toMatch(/Add program|>Check tools</);

  // A title match with an unrelated command must not be treated as this program.
  const spoof = {
    ...saved,
    id: "mcp_spoof",
    origin: "owner",
    title: "Obsidian",
    transport: { kind: "stdio" as const, command: "python3", args: ["other.py"] },
  };
  expect(reviewProgram(obsidian, [spoof])).toContain("Add program");

  expect(reviewProgram(obsidian, [spoof], spoof.id)).not.toContain(">Check tools<");
  const legacy = {
    ...saved,
    origin: "owner",
    transport: { ...saved.transport, command: "npx", args: ["-y", "obsidian-mcp-server@3.7.2"] },
  };
  expect(reviewProgram(obsidian, [legacy], legacy.id)).toContain("can download code");
  expect(reviewProgram(obsidian, [legacy], legacy.id)).not.toContain(">Check tools<");
  for (const change of [
    { workspace_id: "elsewhere" },
    { state: "removed" as const },
    { offered: { assigned: true, current: false } },
    { offered: { assigned: false, current: true } },
  ]) {
    expect(reviewProgram(obsidian, [{ ...saved, ...change }], saved.id)).not.toContain(">Check tools<");
  }
  const readyToCheck = reviewProgram(obsidian, [saved], saved.id);
  expect(readyToCheck).toContain(">Check tools<");
  expect(readyToCheck).toContain("Checking starts this local program");

  const missingKey = {
    ...saved,
    transport: { ...saved.transport, env: { OBSIDIAN_BASE_URL: "" } },
  };
  expect(reviewProgram(obsidian, [missingKey], missingKey.id)).toContain("This service needs an access key");
  expect(reviewProgram(obsidian, [missingKey], missingKey.id)).not.toContain(">Check tools<");

  const asking = {
    ...saved,
    asking: {
      now: "npx",
      secrets: ["OBSIDIAN_API_KEY"],
      sentence: "Allow saved secret?",
      seen: "seen-1",
    },
  };
  expect(reviewProgram(obsidian, [asking], asking.id)).toContain(
    "The account changed. Review it in Connections.",
  );
  expect(reviewProgram(obsidian, [asking], asking.id)).not.toContain(">Check tools<");
  expect(reviewProgram(obsidian, [{ ...saved, restricted: true }], saved.id)).not.toContain(">Check tools<");
  expect(reviewProgram(obsidian, [{ ...saved, enabled: false }], saved.id)).not.toContain(">Check tools<");

  const failed = {
    ...saved,
    state: "failed" as const,
    last_error: "The tool server program could not be found.",
  };
  expect(reviewProgram(obsidian, [failed], failed.id)).toContain(
    "The tool server program could not be found.",
  );

  const replaced = reviewProgram(obsidian, [{ ...saved, id: "mcp_other" }], saved.id);
  expect(replaced).toContain("The account changed");
  expect(replaced).not.toMatch(/Add program|>Check tools</);
});

it("validates paths, clears secret inputs on submit and saves stdio config via mcp.add without running it", async () => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const choose = vi.fn();
  const refresh = vi.fn();
  const calls: { op: string; input: unknown }[] = [];
  fixture.call.mockImplementation(async (op: string, input: unknown) => {
    calls.push({ op, input });
    if (op === "mcp.list") return [];
    if (op === "mcp.add") return { id: "mcp_obsidian" };
    throw new Error(`Unexpected op ${op}`);
  });

  try {
    const paper = programs.find((p) => p.service.name === "Paper")!;
    await act(() =>
      root.render(
        <AppLocalSetup
          service={paper.service}
          program={paper.program}
          choose={choose}
          refresh={refresh}
          refreshing={false}
        />,
      ),
    );
    const addPaper = host.find((el) => el.tagName === "BUTTON" && el.textContent === "Add program")[0]!;
    await act(() => dispatch(host, addPaper, "click", { button: 0 }));
    expect(host.textContent).toContain("Enter the full path to an installed program.");
    expect(calls).toEqual([]);

    const obsidian = programs.find((p) => p.service.name === "Obsidian")!;
    await act(() =>
      root.render(
        <AppLocalSetup
          key="obsidian"
          service={obsidian.service}
          program={obsidian.program}
          choose={choose}
          refresh={refresh}
          refreshing={false}
        />,
      ),
    );
    const secret = host.find(
      (el) =>
        el.tagName === "INPUT" &&
        (el.attributes.get("type") === "password" ||
          (el as unknown as { type?: string }).type === "password"),
    )[0] as unknown as HTMLInputElement;
    const [command, args, cwd] = host.find((el) => el.tagName === "INPUT") as unknown as HTMLInputElement[];
    expect(command!.value || "").toBe("");
    expect(args!.value || "").toBe("");
    secret.value = "synthetic-vault-key";
    const addObsidian = host.find((el) => el.tagName === "BUTTON" && el.textContent === "Add program")[0]!;
    await act(() => dispatch(host, addObsidian, "click", { button: 0 }));
    expect(calls).toEqual([]);
    command!.value = "/Tools/Notes server";
    args!.value = '["--folder",42]';
    await act(() => dispatch(host, addObsidian, "click", { button: 0 }));
    expect(calls).toEqual([]);
    expect(doc.activeElement).toBe(args);
    args!.value = '["--folder","/My Notes",""]';
    cwd!.value = "/My Studio";
    await act(async () => {
      dispatch(host, addObsidian, "click", { button: 0 });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(secret.value).toBe("");
    expect(calls).toEqual([
      { op: "mcp.list", input: {} },
      {
        op: "mcp.add",
        input: {
          name: "Obsidian",
          origin: "import:service-obsidian",
          transport: {
            kind: "stdio",
            command: "/Tools/Notes server",
            args: ["--folder", "/My Notes", ""],
            cwd: "/My Studio",
            env: {
              OBSIDIAN_BASE_URL: "https://127.0.0.1:27124",
              OBSIDIAN_API_KEY: "synthetic-vault-key",
            },
          },
        },
      },
    ]);
    expect(choose).toHaveBeenCalledWith("mcp_obsidian", {
      command: "/Tools/Notes server",
      args: ["--folder", "/My Notes", ""],
      cwd: "/My Studio",
    });
    expect(refresh).toHaveBeenCalledTimes(1);

    fixture.call.mockClear().mockResolvedValueOnce([
      {
        id: "existing",
        workspace_id: "here",
        state: "added",
        transport: {
          kind: "stdio",
          command: command!.value,
          args: ["--folder", "/My Notes", ""],
          cwd: cwd!.value,
        },
      },
    ]);
    secret.value = "synthetic-duplicate";
    await act(() => dispatch(host, addObsidian, "click", { button: 0 }));
    expect(secret.value).toBe("");
    expect(fixture.call.mock.calls).toEqual([["mcp.list", {}]]);
    expect(host.textContent).toContain("already saved");
    expect(choose).toHaveBeenCalledTimes(1);

    // Failed mcp.add still clears the private input and reports the alert without retrying.
    calls.length = 0;
    fixture.call.mockImplementation(async (op: string, input: unknown) => {
      calls.push({ op, input });
      if (op === "mcp.list") return [];
      throw new Error("Simulated failure");
    });
    secret.value = "synthetic-failed-key";
    await act(async () => {
      dispatch(host, addObsidian, "click", { button: 0 });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(secret.value).toBe("");
    expect(host.textContent).toContain("Could not confirm the addition");
    expect(calls.map((c) => c.op)).toEqual(["mcp.list", "mcp.add"]);

    // A policy change during the duplicate check cancels the pending addition.
    const pending = Promise.withResolvers<LocalAccount[]>();
    fixture.call.mockClear().mockReturnValueOnce(pending.promise);
    secret.value = "synthetic-pending";
    await act(() => dispatch(host, addObsidian, "click", { button: 0 }));
    fixture.policy = { data: { allow_personal_integrations: false } };
    await act(() =>
      root.render(
        <AppLocalSetup key="obsidian" {...obsidian} choose={choose} refresh={refresh} refreshing={false} />,
      ),
    );
    expect(host.textContent).toContain("Personal integrations are switched off");
    await act(async () => {
      pending.resolve([]);
      await pending.promise;
    });
    expect(fixture.call.mock.calls).toEqual([["mcp.list", {}]]);
    expect(choose).toHaveBeenCalledTimes(1);
  } finally {
    await act(() => root.unmount());
    fixture.call.mockReset();
  }
});
