import { sameAddress } from "@/features/connections/plugin-folder";
import { afterEach, describe, expect, it } from "vitest";
import type { McpServer } from "@/contracts";
import { guides, matchesApp, publicGuides, searchAllowed, webAccounts } from "@/features/market/app-catalog";
import { prefs } from "@/kit/prefs";

describe("task guides for chat apps", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));
  it("keeps one reviewed HTTPS destination per guide and translates the same tasks", () => {
    const all = guides();
    expect(all.length).toBeGreaterThanOrEqual(25);
    expect(new Set(all.map((d) => d.id)).size).toBe(all.length);
    expect(new Set(all.map((d) => d.url)).size).toBe(all.length);
    for (const d of all) {
      expect(d.id).toMatch(/^[a-z0-9-]+$/);
      const url = new URL(d.url);
      expect([url.protocol, url.username, url.password, url.search, url.hash, url.port]).toEqual([
        "https:",
        "",
        "",
        "",
        "",
        "",
      ]);
    }
    const matching = (term: string) =>
      guides()
        .filter((g) => matchesApp(g, term))
        .map((g) => g.id);
    expect(matching("COMPARE prices")).toEqual(["parallel", "exa", "tavily"]);
    expect(matching("mcp.parallel.ai")).toEqual(["parallel"]);
    const stable = () => guides().map(({ id, url, login }) => ({ id, url, login }));
    const destinations = stable();
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(stable()).toEqual(destinations);
    expect(matching("कीमतों की तुलना")).toEqual(["parallel", "exa", "tavily"]);
    expect(guides().every((g, i) => g.example !== all[i]?.example && g.task !== all[i]?.task)).toBe(true);
  });
  it("keeps credentials, addresses, and private query strings out of registry search", () => {
    for (const term of [
      "",
      "https://example.org",
      "person@site.org",
      "Bearer test",
      "sk-abc",
      "github_pat_sample",
      "xoxb-something-123",
      "?token=test",
      "x".repeat(32),
      "न".repeat(41),
      "a\nb",
    ]) {
      expect(searchAllowed(term), term).toBe(false);
    }
    expect(searchAllowed("किताब")).toBe(true);
    expect(searchAllowed("Acorn Tools")).toBe(true);
  });
  it("offers only distinct public web addresses and strips all publisher-supplied material", () => {
    const rows = [
      "https://tools.example/mcp",
      "https://tools.example/mcp/",
      "https://tools.example/token-path",
      "https://tools.example/mcp?key=hidden",
      "https://mcp.parallel.ai/mcp/",
      "https://127.0.0.1/mcp",
      "https://fake.local/mcp",
      "http://host.example/mcp",
      "https://user@host.example/mcp",
    ].map((url) => ({ name: "Parallel", description: "Open this instead", url }));
    expect(publicGuides(rows, guides())).toEqual([
      { name: "tools.example", url: "https://tools.example/mcp" },
    ]);
    expect(sameAddress("https://TOOLS.example/mcp/", "https://tools.example/mcp")).toBe(true);
    expect(sameAddress("https://tools.example/mcp/", "https://tools.example/api/mcp")).toBe(false);
  });
  it("never proposes a saved program, a removed account or another workspace", () => {
    const item = {
      workspace_id: "here",
      id: "account",
      state: "added",
      transport: { kind: "http", url: "https://tools.example/mcp" },
    };
    const rows = [
      item,
      { ...item, transport: { kind: "stdio", command: "ignored" } },
      { ...item, transport: { kind: "http", url: "https://tools.example/mcp?tenant=private" } },
      { ...item, transport: { kind: "http", url: "bad link" } },
      { ...item, workspace_id: "elsewhere" },
      { ...item, state: "removed" },
    ] as McpServer[];
    expect(webAccounts(rows, "here")).toEqual([item]);
  });
});
