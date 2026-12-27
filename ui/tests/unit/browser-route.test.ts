import { test, expect } from "vitest";
import { browserRoute, checkedLogin, forConnector } from "@/features/connections/browser-route";
import { destinations } from "@/features/connections/catalog";

test("browser routes are bound to both the known destination and the sign-in page", () => {
  const routes = destinations.map(browserRoute).filter((r) => r !== null);
  expect(routes).toHaveLength(destinations.length);
  expect(routes.filter((r) => r.authorize && !r.via)).toHaveLength(24);
  expect(routes.filter((r) => r.authorize)).toHaveLength(25);
  expect(routes.filter((r) => !r.authorize)).toHaveLength(6);
  expect(new Set(destinations.map((d) => d.url)).size).toBe(destinations.length);
  for (const [name, url] of [
    ["GitHub", "https://github.com/login/device"],
    ["Hindsight", "https://api.hindsight.ai/oauth/authorize"],
    ["Mem0", "https://mcp.mem0.ai/authorize"],
    ["Webflow", "https://mcp.webflow.com/oauth/authorize"],
    ["Sentry", "https://mcp.sentry.dev/oauth/authorize"],
    ["Neon", "https://mcp.neon.tech/api/authorize"],
  ] as const)
    expect(routes.find((r) => r.dest.name === name)?.authorize).toBe(url);
  for (const r of routes) {
    expect(browserRoute({ ...r.dest, url: "https://example.org" })).toBeNull();
    if (!r.authorize) continue;
    expect(checkedLogin(r.authorize + "?state=sample", r.authorize)).toBe(r.authorize + "?state=sample");
    for (const wrong of [
      null,
      "javascript:void(0)",
      r.authorize + "/wrong",
      r.authorize.replace("https://", "https://user@"),
      r.authorize.replace("https:", "http:"),
    ])
      expect(checkedLogin(wrong, r.authorize)).toBeNull();
  }
  expect(forConnector("gmail")?.dest.name).toBe("Composio Connect");
  expect(forConnector("higgsfield")?.dest.name).toBe("Higgsfield");
  expect(forConnector("mail")).toBeNull();
});
