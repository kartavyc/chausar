import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { WebhookAccess } from "@/features/routines/webhook-access";
import { prefs } from "@/kit/prefs";

const engine = vi.hoisted(() => ({ supported: vi.fn(), read: vi.fn(), action: vi.fn() }));
vi.mock("@/engine", () => ({
  useHasAll: engine.supported,
  useOp: engine.read,
  useAction: engine.action,
}));
vi.mock("@/kit/time", () => ({ Time: () => <time>10:15</time> }));

const original = prefs.get();
const agents = [{ id: "agt_jay", name: "Blue jay" }];
const active = { id: "cap_fixture", agent_id: "agt_jay", expires_at: 1_767_588_300_000, active: true };
beforeEach(() => {
  engine.supported.mockReturnValue(true);
  engine.read.mockReturnValue({ isSuccess: true, data: { grant: null, review: null } });
  engine.action.mockReturnValue({ isPending: false });
});
afterEach(() => prefs.set(original));

function render(ready = true) {
  return renderToStaticMarkup(
    <WebhookAccess id="wf_parcel" agents={agents} ready={ready} disabled={false} />,
  );
}

it("offers review for a live routine and leaves unsupported or inactive routines alone", () => {
  expect(render(false)).toBe("");
  expect(render()).toContain("Review access");
  expect(engine.read).toHaveBeenCalledWith("routines.webhook_access", { id: "wf_parcel" }, expect.anything());
  engine.supported.mockReturnValue(false);
  expect(render()).toBe("");
});

it("shows the chosen agent, expiry and revoke action without exposing the reference", () => {
  engine.read.mockReturnValue({ isSuccess: true, data: { grant: active } });
  const html = render();
  expect(html).toContain("Blue jay can start this routine until");
  expect(html).toContain("10:15");
  expect(html).toContain("Revoke access");
  expect(html).not.toContain("cap_fixture");
  expect(html).not.toContain("Review access");
});

it("localizes expired access and offers a new review", () => {
  prefs.set({ ...original, language: "hi" });
  engine.read.mockReturnValue({ isSuccess: true, data: { grant: { ...active, active: false } } });
  expect(render()).toContain("पहुँच खत्म हो गई है");
  expect(render()).toContain("पहुँच की समीक्षा करें");
  expect(render(false)).toContain("पहुँच वापस लें");
});
