import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineLog, WorkflowRunView } from "@/contracts";
import { routineOrigin } from "@/features/routines/origin";
import type { Names } from "@/features/workflows/names";
import { RunOrigin } from "@/features/workflows/run-origin";
import { causeWords, startPlace } from "@/features/workflows/words";
import { prefs } from "@/kit/prefs";

vi.mock("@/shell/role", () => ({ useOwner: () => true, useCan: () => () => false }));

const initial = prefs.get();
afterEach(() => prefs.set(initial));
const names = {} as Names;
const log: RoutineLog = {
  id: 1,
  routine_id: "stock",
  run_id: "one",
  due_at: 12,
  at: 12,
  outcome: "done",
  note: null,
  source: "manual",
  provenance: { by: "owner", script: "request" },
};
const web = { source: "webhook", by: "system:workflows" } as const;
const opened = (overrides: Partial<WorkflowRunView>) => {
  const run = {
    id: "one",
    root_run_id: "one",
    mode: "live",
    cause: web,
    created_at: 12,
    started_at: 13,
    input: { via: "agent_webhook", started_on: "another_server", script: "request", secret: "outside text" },
    ...overrides,
  } as WorkflowRunView;
  return renderToStaticMarkup(<RunOrigin run={run} names={names} />);
};

it("shows the server where execution started and never uses the payload, key or viewing device", () => {
  const app = opened({ via: "webhook", started_on: "this_server" });
  expect(app).toContain("A verified web request started this run");
  expect(app).toContain("Started on this Chausar server");
  expect(app).not.toMatch(/agent|outside text|another server|this computer/i);
  const agent = opened({ via: "agent_webhook", started_on: "another_server" });
  expect(agent).toContain("An agent sent an event through the webhook");
  expect(agent).toContain("Started on another Chausar server");
  expect(agent).not.toContain("verified web request");
  const old = opened({ cause: { ...web, key: "agent-call:outside text" } });
  expect(old).toContain("Start location unknown");
  expect(old).not.toMatch(/agent|outside text|another Chausar server|verified web request/i);
  expect(opened({ started_at: null })).not.toMatch(/server|location/i);
  expect(opened({ mode: "dry" })).toContain("Trial. Nothing is sent.");
  expect(opened({ mode: "dry" })).not.toMatch(/verified|web call|agent/i);
  expect(causeWords(web, "retry")).toBe("New attempt with published settings");
});

it("separates a local request from a scheduled script decision, a quiet check and a test", () => {
  const manual = { source: "manual", by: "owner" } as const;
  expect(causeWords(manual, "script_request")).toBe("Requested by a local script");
  expect(opened({ cause: manual, routine_log: log })).toContain("Requested by a local script");
  expect(causeWords(manual)).toBe("Requested by the owner");
  expect(routineOrigin({ ...log, source: "test" }, names)).toBe("Test in a separate conversation");
  const checked: RoutineLog = {
    ...log,
    source: "schedule",
    provenance: { by: "system:routines", script: "check", schedule: { every: "1h", timezone: "UTC" } },
  };
  expect(routineOrigin(checked, names)).toContain("Started by a scheduled script check");
  expect(routineOrigin(checked, names)).toContain("UTC");
  expect(routineOrigin({ ...checked, run_id: null, outcome: "quiet" }, names)).toContain(
    "The script found no work",
  );
  expect(routineOrigin({ ...checked, source: "manual" }, names)).not.toContain("script");
  expect(routineOrigin({ ...checked, run_id: null, outcome: "failed" }, names)).not.toContain("script");
  prefs.set({ ...initial, language: "hi" });
  expect(routineOrigin(log, names)).toContain("स्थानीय स्क्रिप्ट");
  expect(routineOrigin(checked, names)).toContain("स्क्रिप्ट की जाँच");
  expect(opened({ via: "agent_webhook", started_on: "another_server" })).toContain("एजेंट ने वेबहुक");
  expect(opened({ via: "webhook", started_on: "this_server" })).toContain("अनुरोध की पुष्टि");
  expect(startPlace("this_server")).toContain("इसी Chausar सर्वर");
  expect(startPlace("another_server")).toContain("दूसरे Chausar सर्वर");
  expect(startPlace(null)).toContain("जानकारी नहीं है");
});

it("keeps a completed run readable without disclosing an unverified reply", () => {
  const missing = {
    cause: { source: "manual", by: "owner" },
    routine_log: { ...log, agent_step: true, note: "Private answer" },
  } as const;
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...initial, language });
    const html = opened(missing);
    expect(html).toContain(language === "hi" ? "बातचीत उपलब्ध नहीं है" : "Conversation unavailable");
    expect(html).not.toMatch(/Private answer|\/chat\/|Open reply|जवाब खोलें/);
  }
});
