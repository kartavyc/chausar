import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { SitePublication } from "@/contracts";
import { Publication } from "@/features/websites/publication";
import { type Hosting, hostingOf } from "@/features/websites/types";
import { prefs } from "@/kit/prefs";

const engine = vi.hoisted(() => ({ read: vi.fn(), owner: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: engine.read,
  useHas: () => true,
  useAction: () => ({ isPending: false, error: null, mutate: vi.fn(), reset: vi.fn() }),
  useCall: () => vi.fn(),
  useCurrentServer: () => ({ url: "http://127.0.0.1:4680" }),
}));
vi.mock("@/shell/role", () => ({ useOwner: engine.owner }));

const original = prefs.get();
const hosting: Hosting = {
  sites: 3,
  bytes: 4_200_000,
  disk_free: 52_000_000_000,
  room: true,
  limit: { revision: "first", maximum: null },
};
beforeEach(() => engine.owner.mockReturnValue(true));
afterEach(() => prefs.set(original));

function render(extra: { hosting?: Hosting | null }) {
  const data = { revision: "none", live: null, ...extra };
  engine.read.mockReturnValue({ data, isSuccess: true, isPending: false, isLoading: false, error: null });
  return renderToStaticMarkup(
    <Publication siteId="st_lotus" selected={null} onShow={() => {}} onChecks={() => {}} />,
  );
}

it("shows the owner what is published and the space left, with no allowance", () => {
  const html = render({ hosting });
  expect(html).toContain("Published websites on this Chausar: 3 (4.2 MB)");
  expect(html).toContain("Free disk space: 52 GB");
  expect(html).not.toContain("Free some disk space");
});

it("says when the disk is too full, and leaves out free space it could not read", () => {
  expect(render({ hosting: { ...hosting, disk_free: 90_000_000, room: false } })).toContain(
    "Free some disk space before building or publishing another website.",
  );
  const unread = render({ hosting: { ...hosting, disk_free: null } });
  expect(unread).toContain("Published websites on this Chausar: 3");
  expect(unread).not.toContain("Free disk space");
});

it("shows nothing to a teammate or with an engine that does not say it", () => {
  expect(render({})).not.toContain("Published websites");
  engine.owner.mockReturnValue(false);
  expect(render({ hosting })).not.toContain("Published websites");
  expect(hostingOf({ revision: "none" } as SitePublication)).toBeNull();
});

it("is in Hindi too", () => {
  prefs.set({ ...original, language: "hi" });
  const html = render({ hosting: { ...hosting, room: false } });
  expect(html).toContain("इस Chausar पर प्रकाशित वेबसाइटें: 3 (4.2 MB)");
  expect(html).toContain("डिस्क में खाली जगह: 52 GB");
  expect(html).toContain("एक और वेबसाइट बनाने या प्रकाशित करने से पहले");
});

it("explains when a server limit stops new links independently of disk space", () => {
  const html = render({ hosting: { ...hosting, limit: { revision: "first", maximum: 3 } } });
  expect(html).toContain("Website limit for this server is 3.");
  expect(html).toContain("There is no room for another link.");
  expect(html).not.toContain("Free some disk space");
});
