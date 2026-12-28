import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ConnectStep } from "@/contracts";
import { LinqCallback, LinqFields } from "@/features/connections/linq";
import { prefs } from "@/kit/prefs";

const server = vi.hoisted(() => ({ url: "http://127.0.0.1:5555" }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCurrentServer: () => server,
  useWorkspace: () => ({ id: "one" }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({
    query: { isLoading: false },
    team: [
      { id: "here", workspace_id: "one", state: "active", name: "Helper" },
      { id: "elsewhere", workspace_id: "two", state: "active", name: "Elsewhere" },
      { id: "away", workspace_id: "one", state: "archived", name: "Away" },
      { id: "hidden", workspace_id: "one", state: "active", hidden: true, name: "Hidden" },
    ],
  }),
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  server.url = "http://127.0.0.1:5555";
});

function form(agent?: string) {
  const step: Extract<ConnectStep, { step: "form" }> = {
    step: "form",
    connection_id: "line_1",
    title: "Linq",
    setup: [],
    fields: [
      { name: "agent_id", label: "Agent for this line", secret: false, required: true, default: agent },
      { name: "line", label: "Linq number", secret: false, required: true, default: "+15550001111" },
      { name: "api_key", label: "API key", secret: true, required: true },
      { name: "signing_secret", label: "Signing secret", secret: true, required: true },
    ],
  };
  return renderToStaticMarkup(<LinqFields form={step} busy={false} />);
}

it("shows the callback before asking for secrets, without a local URL or server token", () => {
  const html = form();
  expect(html).toContain("/hooks/connect/linq/line_1");
  expect(html).toContain("message.received");
  expect(html).toContain("message.failed");
  expect(html).not.toContain("127.0.0.1");
  expect(html).toContain("public HTTPS relay");
  expect(html.match(/type="password"/g)).toHaveLength(2);
  expect(html).toContain("Setup checks the fields locally");
  server.url = "https://hooks.example.test/account?token=private";
  const remote = renderToStaticMarkup(<LinqCallback id="line_2" />);
  expect(remote).toContain("https://hooks.example.test/hooks/connect/linq/line_2");
  expect(remote).not.toContain("private");
});

it("requires an explicit active agent in this workspace and explains how to recover in Hindi", () => {
  for (const agent of [undefined, "away", "hidden", "elsewhere"]) {
    const html = form(agent);
    expect(html).toMatch(/name="agent_id" value=""/);
    expect(html).toMatch(/<button[^>]*disabled[^>]*>[^<]*Save Linq line/);
  }
  expect(form("here")).toMatch(/name="agent_id" value="here"/);
  prefs.set({ ...original, language: "hi" });
  const hindi = form("away");
  expect(hindi).toContain("इस नंबर के लिए एजेंट");
  expect(hindi).toContain("एजेंट बदलने के लिए");
  expect(hindi).toContain("Linq नंबर सहेजें");
  expect(hindi).toContain("हस्ताक्षर की गुप्त कुंजी");
});
