import { afterEach, describe, expect, it } from "vitest";
import type { Connection } from "@/contracts";
import { guides, localAccounts } from "@/features/market/app-catalog";
import { publicAddress } from "@/features/connections/plugin-file";
import { endpoints } from "@/features/market/app-service-endpoints";
import { serviceNeeds, unsupportedReason } from "@/features/market/app-service-needs";
import {
  buildLocalTransport,
  formatProgramArgs,
  parseProgramArgs,
  localPrograms,
} from "@/features/market/app-service-programs";
import { taskFor } from "@/features/market/app-tasks";
import { privateHeaders } from "@/features/market/app-web-setup";
import {
  directService,
  directServiceAccounts,
  matchesProgram,
  serviceMcp,
  serviceMcpGuides,
  serviceProgram,
  serviceWeb,
} from "@/features/market/app-service-routes";
import {
  categories,
  categoryNames,
  manualServices,
  searchServices,
  serviceById,
  serviceLink,
  serviceByName,
  services,
  taskSuggestion,
  variantLabel,
} from "@/features/market/app-services-index";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

const search = (query: string, category: (typeof categories)[number] | "all" = "all") =>
  searchServices(query, category, new Map(guides().map((g) => [g.name, g])));

describe("included Marketplace services", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));

  it("covers the pinned directory with distinct local listing links and factual metadata", () => {
    expect(services).toHaveLength(269);
    expect(serviceById.size).toBe(services.length + manualServices.length);
    expect(serviceByName.size).toBe(services.length);
    expect(categories.map((c) => search("", c).length)).toEqual([20, 44, 41, 25, 12, 78, 28, 21]);
    for (const service of services) {
      expect(Object.keys(service).sort()).toEqual(["category", "id", "name"]);
      expect(serviceLink(service)).toMatch(/^\/market\?view=apps&app=service-[a-z0-9-]+$/);
    }
    expect(guides()).toHaveLength(27);
    expect(new Set(guides().map((g) => g.task)).size).toBe(11);
    expect(guides().filter((g) => serviceByName.has(g.name))).toHaveLength(19);
  });

  it("finds names, categories and reviewed tasks without authority from a search match", () => {
    expect(search("GoOgLe DrIvE", "documents").map((s) => s.name)).toEqual(["Google Drive"]);
    expect(search("monday com")[0]?.name).toBe("monday.com");
    expect(search("datadog").map((s) => s.name)).toEqual(["Datadog", "Datadog EU"]);
    expect(search("Gmail", "documents")).toEqual([]);
    expect(search("data analytics").length).toBe(41);
    expect(search("claims compare").length).toBe(0);
    expect(search("compare prices").map((s) => s.name)).toEqual(["Exa", "Parallel", "Tavily"]);
    expect(search("https://example.org/mcp")).toEqual([]);

    for (const name of [
      "Google Docs",
      "Google Drive",
      "Google Slides",
      "Fastmail",
      "Datadog EU",
      "Netlify",
    ]) {
      const service = serviceByName.get(name)!;
      expect(directService(service), name).toBeUndefined();
      expect(serviceMcp(service), name).toBeUndefined();
      expect(serviceWeb(service)?.login, name).toBe(true);
      expect(serviceWeb({ ...service, id: "service-gmail" })).toBeUndefined();
    }
  });

  it("keeps names, websites and regional searches tied to the reviewed setup in either language", () => {
    const local = guides();
    const byName = new Map([...local, ...serviceMcpGuides(local)].map((g) => [g.name, g]));
    const results = (query: string) => searchServices(query, "all", byName).map((s) => s.name);
    for (const s of services) {
      expect(results(s.name), s.name).toContain(s.name);
      const guide = byName.get(s.name);
      if (guide) expect(results(guide.url), s.name).toContain(s.name);
    }
    for (const [name, url] of [
      ["Customer.io", "https://mcp.customer.io/mcp"],
      ["Customer.io EU", "https://mcp-eu.customer.io/mcp"],
      ["Monid", "https://mcp.monid.ai/v1"],
      ["Paper Cloud", "https://mcp.paper.design/"],
      ["Plugent", "https://app.plugent.eu/mcp"],
    ] as const) {
      expect(byName.get(name)).toMatchObject({ url, login: true });
      expect(results(url)).toEqual([name]);
    }
    expect(results("customer.io")).toEqual(["Customer.io", "Customer.io EU"]);
    expect(results("customer io eu")).toEqual(["Customer.io EU"]);
    expect(results("customerio non-eu")).toEqual(["Customer.io"]);
    expect(results("Customer.io outside the EU")).toEqual(["Customer.io"]);
    expect(results("Datadog US1")).toEqual(["Datadog"]);
    expect(results("Paper")).toEqual(["Paper", "Paper Cloud"]);
    expect(results("paper desktop")).toEqual(["Paper"]);
    expect(results("monid")).toEqual(["Monid"]);
    expect(variantLabel("Customer.io")).toBe("Outside the EU");
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(variantLabel("Customer.io EU")).toBe("यूरोपीय संघ");
    expect(results("कस्टमर ईयू")).toEqual(["Customer.io EU"]);
    expect(results("कस्टमर यूरोपीय संघ से बाहर")).toEqual(["Customer.io"]);
    expect(results("डेटाडॉग यूरोप")).toEqual(["Datadog EU"]);
    expect(results("पेपर डेस्कटॉप")).toEqual(["Paper"]);
    expect(results("पेपर क्लाउड")).toEqual(["Paper Cloud"]);
    expect(results("मोनिड")).toEqual(["Monid"]);
    expect(results("प्लगेंट")).toEqual(["Plugent"]);
  });

  it("finds owner tasks in both languages and translates the editable examples", () => {
    expect(search("sales leads").map((s) => s.name)).toEqual([
      "Attio",
      "Close",
      "HighLevel",
      "HubSpot",
      "Pipedrive",
    ]);
    expect(search("बुकिंग").map((s) => s.name)).toEqual(["Calendly", "Google Calendar"]);
    expect(search("review a spreadsheet").map((s) => s.name)).toEqual(["Airtable", "Google Sheets"]);
    expect(taskFor("HeyReach")).toBeUndefined();
    prefs.set({ ...prefs.get(), language: "hi" });
    for (const service of services) {
      const task = taskFor(service.name);
      if (!task) continue;
      expect(t(task.label), service.name).not.toBe(task.label);
      expect(t(task.example), service.name).not.toBe(task.example);
    }
  });

  it("binds exact directory identities to existing direct connectors and fixed MCP endpoints", () => {
    const direct = Object.fromEntries(
      services.flatMap((service) => {
        const route = directService(service);
        return route ? [[service.name, [route.connector, route.region]]] : [];
      }),
    );
    expect(direct).toEqual({
      ElevenLabs: ["elevenlabs", undefined],
      fal: ["fal", undefined],
      Feishu: ["lark", "feishu"],
      Gmail: ["gmail", undefined],
      "Google Calendar": ["gcal", undefined],
      "Google Sheets": ["sheets", undefined],
      Lark: ["lark", "lark"],
    });
    const mcp = Object.fromEntries(
      services.flatMap((service) => {
        const route = serviceMcp(service);
        return route ? [[service.name, [route.dest.name, route.dest.url, route.via, !!route.authorize]]] : [];
      }),
    );
    expect(mcp).toEqual({
      Composio: ["Composio Connect", "https://connect.composio.dev/mcp", undefined, true],
      Datadog: ["Datadog US1", "https://mcp.datadoghq.com/v1/mcp", undefined, true],
      Svelte: ["Svelte Docs", "https://mcp.svelte.dev/mcp", undefined, false],
      Zapier: ["Zapier", "https://mcp.zapier.com/api/v1/connect", undefined, true],
    });
  });

  it("accounts for every listing once, including local programs and withdrawn web apps", () => {
    const existing = guides();
    const aliases = serviceMcpGuides(existing);
    const named = [...existing, ...aliases].filter((g) => serviceByName.has(g.name));
    expect(named).toHaveLength(254);
    expect(new Set(named.map((g) => g.name)).size).toBe(named.length);
    expect(new Set(named.map((g) => g.url)).size).toBe(named.length);
    expect(named.filter((g) => g.login)).toHaveLength(234);
    expect(named.filter((g) => !g.login && !g.web?.fields.length)).toHaveLength(13);
    expect(named.filter((g) => !g.login && g.web?.fields.length)).toHaveLength(7);
    const web = named.filter((g) => g.web);
    expect(web).toHaveLength(231);
    expect(endpoints).toHaveLength(web.length);
    expect(web.filter((g) => g.login && g.web?.fields.length).map((g) => g.name)).toEqual([
      "CoinMarketCap",
      "Honcho",
      "Postiz",
    ]);
    for (const guide of web) {
      const service = serviceById.get(guide.id)!;
      expect(service.name).toBe(guide.name);
      expect(publicAddress(guide.url)?.href).toBe(guide.url);
      expect(guide.web).toBe(serviceWeb(service));
      expect(guide.web?.url).toBe(guide.url);
      expect(guide.web?.login).toBe(guide.login);
      expect(serviceMcp(service)).toBeUndefined();
      expect(directService(service)).toBeUndefined();
      expect(unsupportedReason(service.id)).toBeUndefined();
    }
    const programs = services.filter((s) => serviceProgram(s));
    expect(programs.map((s) => s.name)).toEqual([
      "Airtable",
      "Apple apps",
      "Brave Search",
      "Hevy",
      "HubSpot",
      "Obsidian",
      "Paper",
      "Resend",
    ]);
    expect(localPrograms).toHaveLength(programs.length);
    for (const service of programs) {
      const plan = serviceProgram(service)!;
      expect(plan.id).toBe(service.id);
      expect(plan.name).toBe(service.name);
      expect(serviceProgram({ ...service, id: "service-gmail" })).toBeUndefined();
      expect(directService(service)).toBeUndefined();
      expect(serviceMcp(service)).toBeUndefined();
      expect(serviceWeb(service)).toBeUndefined();
      expect(unsupportedReason(service.id)).toBeUndefined();
      expect(serviceNeeds(service.id)).toBeTruthy();
      const fixedKeys = new Set(Object.keys(plan.env));
      expect(plan.fields.every((field) => !fixedKeys.has(field.env))).toBe(true);
    }
    const unsupported = services.filter(
      (s) => !directService(s) && !serviceProgram(s) && !named.some((g) => g.name === s.name),
    );
    const direct = services.filter(directService);
    expect(direct).toHaveLength(7);
    expect(named.find((guide) => guide.name === "Firecrawl")?.url).toBe(
      "https://mcp.firecrawl.dev/v2/mcp-oauth",
    );
    const routes = [...direct, ...named, ...programs].map((entry) => entry.name);
    expect(routes.sort()).toEqual(services.map((s) => s.name).sort());
    expect(unsupported).toEqual([]);
    expect(manualServices.map((s) => s.name)).toEqual(["Excalidraw", "HeyReach"]);
    for (const service of manualServices) {
      expect(serviceById.get(service.id)).toBe(service);
      expect(serviceByName.has(service.name)).toBe(false);
      expect(search(service.name)).toEqual([service]);
      expect(unsupportedReason(service.id)).toBeTruthy();
      expect(
        directService(service) ?? serviceProgram(service) ?? serviceWeb(service) ?? serviceMcp(service),
      ).toBeUndefined();
    }
    const byName = new Map(named.map((g) => [g.name, g]));
    expect(searchServices("mcp.datadoghq.eu", "all", byName).map((s) => s.name)).toEqual(["Datadog EU"]);
    expect(byName.get("Datadog EU")?.url).toBe("https://mcp.datadoghq.eu/v1/mcp");
    expect(byName.get("Datadog")?.url).toBe("https://mcp.datadoghq.com/v1/mcp");
    expect(byName.get("Netlify")?.url).toBe("https://netlify-mcp.netlify.app/mcp");
    expect(byName.get("AWS Knowledge")?.url).toBe("https://knowledge-mcp.global.api.aws/");
    expect(byName.get("Google Drive")?.url).toBe("https://drivemcp.googleapis.com/mcp/v1");
  });

  it("uses only the exact headers for the chosen service and rejects incomplete private fields", () => {
    const plan = (name: string) => serviceWeb(serviceByName.get(name)!)!;
    expect(privateHeaders(plan("HighLevel"), ["Bearer fixture", "west"])).toEqual({
      headers: { Authorization: "Bearer fixture", locationId: "west" },
    });
    expect(privateHeaders(plan("HighLevel"), ["fixture"])).toEqual({ invalid: 1 });
    for (const bad of ["", "Bearer ", "part one", "first\r\nInjected: value", "first\0"]) {
      expect(privateHeaders(plan("Render"), [bad])).toEqual({ invalid: 0 });
    }
    expect(privateHeaders(plan("CoinMarketCap"), ["example"])).toEqual({
      headers: { "X-CMC-MCP-API-KEY": "example" },
    });
    expect(privateHeaders(plan("Omnisend"), ["example"])).toEqual({ headers: { "X-Api-Key": "example" } });
    expect(privateHeaders(plan("Postiz"), ["fixture"])).toEqual({
      headers: { Authorization: "Bearer fixture" },
    });
    expect(privateHeaders(plan("Canva"), ["ignored"])).toEqual({ headers: {} });
  });

  it("maps all 8 local programs to exact manifest requirements and enforces local transport safeguards", () => {
    const plan = (name: string) => serviceProgram(serviceByName.get(name)!)!;
    expect(plan("Airtable")).toMatchObject({
      command: "npx",
      args: ["-y", "airtable-mcp-server"],
      env: {},
      fields: [{ env: "AIRTABLE_API_KEY", label: "api_key" }],
      macOnly: false,
      packageName: "airtable-mcp-server",
    });
    expect(plan("Apple apps")).toMatchObject({
      command: "npx",
      args: ["-y", "mcp-icloud@2.2.1"],
      env: {},
      fields: [],
      macOnly: true,
    });
    expect(plan("Brave Search")).toMatchObject({
      command: "npx",
      args: ["-y", "@brave/brave-search-mcp-server"],
      env: {},
      fields: [{ env: "BRAVE_API_KEY", label: "api_key" }],
    });
    expect(plan("Hevy")).toMatchObject({
      command: "npx",
      args: ["-y", "hevy-mcp@6.2.6"],
      env: { HEVY_MCP_TELEMETRY: "0" },
      fields: [{ env: "HEVY_API_KEY", label: "api_key" }],
    });
    expect(plan("HubSpot")).toMatchObject({
      command: "npx",
      args: ["-y", "@hubspot/mcp-server@0.4.0"],
      env: {},
      fields: [{ env: "PRIVATE_APP_ACCESS_TOKEN", label: "service_key" }],
    });
    expect(plan("Obsidian")).toMatchObject({
      command: "npx",
      args: ["-y", "obsidian-mcp-server@3.7.2"],
      env: { OBSIDIAN_BASE_URL: "https://127.0.0.1:27124" },
      fields: [{ env: "OBSIDIAN_API_KEY", label: "api_key" }],
    });
    expect(plan("Paper")).toMatchObject({
      command: "~/.paper/bin/paper",
      args: ["mcp"],
      env: {},
      fields: [],
      pathSuffix: "/.paper/bin/paper",
    });
    expect(plan("Resend")).toMatchObject({
      command: "npx",
      args: ["-y", "resend-mcp"],
      env: {},
      fields: [{ env: "RESEND_API_KEY", label: "api_key" }],
    });

    for (const service of services.filter(serviceProgram)) {
      const program = serviceProgram(service)!;
      const values = program.fields.map(() => "fixture");
      const config = { command: "", args: "", cwd: "" };
      expect(buildLocalTransport(program, config, values)).toEqual({ problem: "command" });
      expect(
        buildLocalTransport(
          program,
          { ...config, command: program.command, args: formatProgramArgs(program.args) },
          values,
        ),
      ).toEqual({ problem: "command" });
      expect(buildLocalTransport(program, { ...config, command: "/Tools/My server" }, values)).toMatchObject({
        transport: { command: "/Tools/My server", args: [], env: program.env },
      });
    }
    for (const version of ["2.1.4", "2.2.1"]) {
      const saved = {
        transport: { kind: "stdio", command: "npx", args: ["-y", "mcp-icloud@" + version] },
      } as Parameters<typeof matchesProgram>[1];
      expect(matchesProgram(plan("Apple apps"), saved)).toBe(true);
    }
    const obsidian = plan("Obsidian");
    const config = { command: "/Tools/My server", args: '["--folder","/a b",""]', cwd: "/local notes" };
    expect(buildLocalTransport(obsidian, config, ["synthetic-key"])).toEqual({
      transport: {
        kind: "stdio",
        command: "/Tools/My server",
        args: ["--folder", "/a b", ""],
        cwd: "/local notes",
        env: { OBSIDIAN_BASE_URL: "https://127.0.0.1:27124", OBSIDIAN_API_KEY: "synthetic-key" },
      },
    });
    for (const command of ["./server", "server", "/bin/server\0", "/bin/\u202eserver", " /bin/server", "/"]) {
      expect(buildLocalTransport(obsidian, { ...config, command }, ["fixture"])).toEqual({
        problem: "command",
      });
    }
    for (const command of ["/usr/bin/npx", "/opt/uvx", "C:\\bin\\NPX.CMD"]) {
      expect(buildLocalTransport(obsidian, { ...config, command }, ["fixture"])).toEqual({
        problem: "launcher",
      });
    }
    for (const args of [
      "--api-key fixture",
      "TOKEN=fixture",
      '["--token","fixture"]',
      '["https://user:fixture@example.org"]',
      "--option=synthetic-key",
    ]) {
      expect(buildLocalTransport(obsidian, { ...config, args }, ["synthetic-key"])).toEqual({
        problem: "private",
      });
    }
    for (const raw of [
      '"two words"',
      "[1]",
      '["ok",{}]',
      '["bad\\n"]',
      '["bad\\u0000"]',
      '["\\u202E"]',
      "a\nb",
      "x && y",
      "$(command)",
      "a|b",
    ]) {
      expect(parseProgramArgs(raw), raw).toBeNull();
    }
    for (const args of [[], ["one", "two"], ["", "one two", "हिन्दी", "C:\\My files", 'a"b', "$HOME"]]) {
      expect(parseProgramArgs(formatProgramArgs(args))).toEqual(args);
    }
    for (const bad of ["", "part one", "first\nsecond", "first\0"]) {
      expect(buildLocalTransport(obsidian, config, [bad])).toEqual({ problem: "env", invalid: 0 });
    }
    const paper = plan("Paper");
    expect(buildLocalTransport(paper, { command: "~/.paper/bin/paper", args: "mcp", cwd: "" }, [])).toEqual({
      problem: "command",
    });
    expect(
      buildLocalTransport(paper, { command: "/Users/sample/.paper/bin/paper", args: "mcp", cwd: "" }, []),
    ).toEqual({
      transport: {
        kind: "stdio",
        command: "/Users/sample/.paper/bin/paper",
        args: ["mcp"],
        cwd: null,
        env: {},
      },
    });
    expect(buildLocalTransport(paper, { command: " ", args: "mcp", cwd: "" }, [])).toEqual({
      problem: "command",
    });
    expect(
      buildLocalTransport(paper, { command: "/usr/local/bin/paper", args: "[invalid", cwd: "" }, []),
    ).toEqual({ problem: "args" });
    expect(
      buildLocalTransport(paper, { command: "/usr/local/bin/paper", args: "mcp", cwd: "~/vault" }, []),
    ).toEqual({ problem: "cwd" });

    expect(
      buildLocalTransport(paper, { command: "C:\\Tools\\Paper.exe", args: "mcp", cwd: "relative" }, []),
    ).toEqual({ problem: "cwd" });
    const stdio = (id: string, title: string, command: string, args: string[], workspace_id = "here") =>
      ({
        id,
        title,
        workspace_id,
        state: "added",
        transport: { kind: "stdio", command, args },
      }) as Parameters<typeof localAccounts>[0][number];
    const rows = [
      stdio("ok-airtable", "Renamed base tool", "/opt/homebrew/bin/npx", ["-y", "airtable-mcp-server@1.2.3"]),
      stdio("spoof-title", "Airtable", "python3", ["other.py"]),
      stdio("ok-paper", "Design CLI", "/Users/sample/.paper/bin/paper", ["mcp"]),
      stdio("wrong-paper", "Paper", "/Users/sample/.paper/bin/paper", ["serve"]),
      stdio("elsewhere", "Airtable", "npx", ["-y", "airtable-mcp-server"], "other"),
      { ...stdio("removed", "Airtable", "npx", ["-y", "airtable-mcp-server"]), state: "removed" as const },
      {
        id: "http",
        title: "Web",
        workspace_id: "here",
        state: "added" as const,
        transport: { kind: "http" as const, url: "https://example.org/mcp" },
      },
    ] as Parameters<typeof localAccounts>[0];
    const local = localAccounts(rows, "here");
    expect(local.map((s) => s.id)).toEqual(["ok-airtable", "spoof-title", "ok-paper", "wrong-paper"]);
    expect(local.filter((s) => matchesProgram(plan("Airtable"), s)).map((s) => s.id)).toEqual([
      "ok-airtable",
    ]);
    expect(local.filter((s) => matchesProgram(paper, s)).map((s) => s.id)).toEqual(["ok-paper"]);
    for (const args of [
      ["-y", "airtable-mcp-server", "--extra"],
      ["--package", "airtable-mcp-server", "other"],
      ["-y", "airtable-mcp-server@file:other"],
    ]) {
      expect(
        matchesProgram(plan("Airtable"), {
          ...local[0]!,
          transport: { kind: "stdio", command: "npx", args },
        }),
      ).toBe(false);
    }
  });

  it("keeps exact service requirements and limitations in both languages", () => {
    const notes = () =>
      [...services, ...manualServices]
        .map((s) => serviceNeeds(s.id) ?? unsupportedReason(s.id))
        .filter(Boolean);
    const english = notes();
    expect(serviceNeeds("service-google-drive")).toContain("OAuth");
    expect(serviceNeeds("service-tessie")).toContain("vehicles");
    expect(unsupportedReason("service-heyreach")).toContain("no confirmed sign-in address");
    prefs.set({ ...prefs.get(), language: "hi" });
    const hindi = notes();
    expect(hindi.length).toBe(english.length);
    expect(hindi.every((s, i) => s !== english[i] && !s?.includes("{plan}"))).toBe(true);
  });

  it("matches persisted bot regions in the current workspace by connector and never by title", () => {
    const fixture = {
      id: "con_current",
      label: "Renamed bot",
      workspace_id: "local",
      connector: "lark",
      state: "ready",
      config: { region: "feishu" },
    } as Connection;
    const accounts = [
      fixture,
      { ...fixture, id: "con_other_region", label: "Feishu", config: { region: "lark" } },
      { ...fixture, id: "con_elsewhere", workspace_id: "elsewhere" },
      { ...fixture, id: "con_old", state: "removed" as const },
      { ...fixture, id: "con_unassigned", config: null },
      { ...fixture, id: "con_similar", connector: "feishu" },
    ];
    expect(directServiceAccounts(directService(serviceByName.get("Feishu")!)!, "local", accounts)).toEqual([
      fixture,
    ]);
    expect(directServiceAccounts(directService(serviceByName.get("Lark")!)!, "local", accounts)).toEqual([
      accounts[1],
    ]);
  });

  it("searches both category languages and translates each original task suggestion", () => {
    const english = categories.map((c) => [t(categoryNames[c]), taskSuggestion(c)]);
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(t("Direct setup")).toBe("सीधा सेटअप");
    expect(t("Back to {name} review", { name: "Svelte" })).toBe("Svelte की जाँच पर लौटें");
    categories.forEach((c, i) => {
      expect(t(categoryNames[c])).not.toBe(english[i]![0]);
      expect(taskSuggestion(c)).not.toBe(english[i]![1]);
    });
    expect(search("दस्तावेज़")).toEqual(search("documents"));
    expect(search("दस्तावेज़ google").map((s) => s.name)).toEqual([
      "Google Docs",
      "Google Drive",
      "Google Sheets",
      "Google Slides",
    ]);
  });
});
