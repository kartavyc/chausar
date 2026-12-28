import { afterEach, describe, expect, it } from "vitest";
import type { Connection } from "@/contracts";
import { guides } from "@/features/market/app-catalog";
import { directService, directServiceAccounts, serviceMcp } from "@/features/market/app-service-routes";
import {
  categories,
  categoryNames,
  searchServices,
  serviceById,
  serviceLink,
  serviceByName,
  services,
  taskSuggestion,
} from "@/features/market/app-services-index";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

const search = (query: string, category: (typeof categories)[number] | "all" = "all") =>
  searchServices(query, category, new Map(guides().map((g) => [g.name, g])));

describe("included Marketplace services", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));

  it("covers the pinned directory with distinct local listing links and factual metadata", () => {
    expect(services).toHaveLength(267);
    expect(serviceById.size).toBe(267);
    expect(serviceByName.size).toBe(267);
    expect(categories.map((c) => search("", c).length)).toEqual([19, 44, 41, 25, 12, 78, 27, 21]);
    for (const service of services) {
      expect(Object.keys(service).sort()).toEqual(["category", "id", "name"]);
      expect(serviceLink(service)).toMatch(/^\/market\?view=apps&app=service-[a-z0-9-]+$/);
    }
    expect(guides()).toHaveLength(27);
    expect(new Set(guides().map((g) => g.task)).size).toBe(11);
    expect(guides().filter((g) => serviceByName.has(g.name))).toHaveLength(18);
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
