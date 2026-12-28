import { afterEach, describe, expect, it } from "vitest";
import { guides } from "@/features/market/app-catalog";
import {
  categories,
  categoryNames,
  reviewedDestination,
  searchServices,
  serviceById,
  serviceLink,
  serviceByName,
  services,
  taskSuggestion,
} from "@/features/market/app-services-index";
import { destinations } from "@/features/connections/catalog";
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

    const routes = services.flatMap((service) => {
      const destination = reviewedDestination(service);
      return destination ? [destination] : [];
    });
    expect(routes).toEqual(destinations.filter((d) => d.name === "Zapier"));
    expect(reviewedDestination(serviceByName.get("Datadog")!)).toBeUndefined();
    expect(reviewedDestination(serviceByName.get("Composio")!)).toBeUndefined();
  });

  it("searches both category languages and translates each original task suggestion", () => {
    const english = categories.map((c) => [t(categoryNames[c]), taskSuggestion(c)]);
    prefs.set({ ...prefs.get(), language: "hi" });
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
