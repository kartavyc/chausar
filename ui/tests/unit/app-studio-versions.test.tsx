import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ProjectCompared, ProjectVersions } from "@/features/app-studio/operations";
import { ProjectVersionsPanel, Review } from "@/features/app-studio/project-versions";
import { prefs } from "@/kit/prefs";

const role = vi.hoisted(() => ({ may: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => ({ call: vi.fn() }),
  useWorkspace: () => ({ id: "ws_fixture" }),
}));
vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  Time: () => null,
}));
vi.mock("@/shell/role", () => ({ useMay: () => role.may }));

const version = (id: string, label: string) => ({
  id,
  label,
  files: 3,
  bytes: 120,
  by: "owner",
  created_at: 0,
});
const state: ProjectVersions = {
  current: "now",
  saved: true,
  busy: false,
  too_many: false,
  items: [version("b", "After project request"), version("a", "Before project request")],
  older: false,
};

function panel(over: Partial<ProjectVersions> = {}, quiet = false) {
  const client = new QueryClient();
  client.setQueryData(["app_studio.versions", "ws_fixture", "field-notes"], {
    pages: [{ ...state, ...over }],
    pageParams: [null],
  });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <ProjectVersionsPanel slug="field-notes" quiet={quiet} onRestored={async () => undefined} />
    </QueryClientProvider>,
  );
}

const compared: ProjectCompared = {
  current: "now",
  app: { id: "file_app", version: 1, sha256: "a", size: 10 },
  unchanged: 1,
  changes: [
    {
      path: "App Studio/field-notes/data/prices.csv",
      change: "removed",
      // oxlint-disable-next-line unicorn/no-thenable -- the engine's field name
      then: { id: "file_p", version: 1, sha256: "p", size: 20 },
      now: null,
    },
    {
      path: "App Studio/field-notes/idea.md",
      change: "added",
      // oxlint-disable-next-line unicorn/no-thenable -- the engine's field name
      then: null,
      now: { id: "file_i", version: 1, sha256: "i", size: 5 },
    },
  ],
};

function review(over: Partial<ProjectCompared> = {}, blocked: string | null = null, may = true) {
  const client = new QueryClient();
  client.setQueryData(["app_studio.compare", "ws_fixture", "field-notes", "a"], { ...compared, ...over });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Review
        slug="field-notes"
        version="a"
        busy={false}
        blocked={blocked}
        onRestore={may ? () => undefined : undefined}
      />
    </QueryClientProvider>,
  );
}

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  role.may = true;
});

it("offers a review of each version except the one the project is at", () => {
  const html = panel();
  expect(html).toContain("After project request");
  expect(html).toContain("Project now");
  expect(html.match(/Review changes/g)).toHaveLength(1);
  expect(html).not.toContain("Save project version");
  expect(panel({ saved: false }).match(/Review changes/g)).toHaveLength(2);
  expect(panel({ saved: false })).toContain("Save project version");
  role.may = false;
  expect(panel({ saved: false })).not.toContain("Save project version");
});

it("adds nothing to a project that cannot open and has no version", () => {
  expect(panel({ items: [] }, true)).toBe("");
  expect(panel({}, true)).toContain("Review changes");
});

it("says what happens to each file before a restore", () => {
  const html = review();
  expect(html).toContain("data/prices.csv");
  expect(html).not.toContain("App Studio/field-notes");
  expect(html).toContain("Removed since. Restoring brings it back.");
  expect(html).toContain("Added since. Restoring moves it to the trash.");
  expect(html).toContain("Restore project");
  expect(review({}, null, false)).not.toContain("Restore project");
});

it("shows the review in Hindi", () => {
  prefs.set((previous) => ({ ...previous, language: "hi" }));
  expect(panel()).toContain("प्रोजेक्ट के संस्करण");
  expect(review()).toContain("बाद में हटाई गई। वापस लाने पर यह लौट आएगी।");
});
