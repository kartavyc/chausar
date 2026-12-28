import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { AppGuide, WebAccount } from "@/features/market/app-catalog";
import { AppReview } from "@/features/market/app-review";
import { serviceMcpGuides } from "@/features/market/app-service-routes";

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

afterEach(() => {
  fixture.policy = { data: null };
  expect(fixture.call).not.toHaveBeenCalled();
});

it("offers a reviewed add for all new web routes in a personal workspace without contacting the service", () => {
  expect(web).toHaveLength(228);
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

it("keeps client registration, missing headers and stale accounts out of tool checks", () => {
  const saved = (guide: AppGuide) =>
    ({
      id: "selected",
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
  expect(review(high, [{ ...partial, restricted: true }], partial.id)).not.toContain(">Check tools<");
});
