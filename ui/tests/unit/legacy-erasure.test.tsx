import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LegacyErasure } from "@/features/settings/legacy-erasure";
import type { Dialog } from "@/kit";
import { Document, dispatch } from "./fake-dom";

const { finish, list, invalidate, session } = vi.hoisted(() => ({
  finish: vi.fn(),
  list: vi.fn(),
  invalidate: vi.fn(),
  session: { workspace: "ws_studio", supported: true, status: "online" },
}));

vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => ({ invalidateQueries: invalidate }) }));
vi.mock("@/engine", () => ({
  asError: (cause: unknown) => cause,
  useAction: () => ({ mutateAsync: finish, isPending: false }),
  useCurrentServer: () => ({ id: "studio", url: "http://localhost" }),
  useHasAll: () => session.supported,
  useOp: (_op: string, input: unknown, options: { enabled: boolean }) =>
    options.enabled ? list(input) : { isPending: true },
  useStatus: () => ({ state: session.status }),
  useWorkspace: () => ({ id: session.workspace, timezone: "Asia/Kolkata" }),
}));
vi.mock(import("@/kit"), async (importOriginal) => ({
  ...(await importOriginal()),
  Dialog: ({ title, children, actions }: ComponentProps<typeof Dialog>) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
}));

const entry = { record: "obj_fixture_42", archived_at: Date.UTC(2025, 5, 10, 20) };
const review = `Review cleanup for ${entry.record}`;
let dom: Document;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  Object.assign(session, { workspace: "ws_studio", supported: true, status: "online" });
  invalidate.mockReset();
  finish.mockReset();
  list.mockReset().mockImplementation(() => ({ data: { records: [entry], next: null } }));
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

async function show(owner = true) {
  await act(async () => root.render(<LegacyErasure owner={owner} device="test-device" />));
}

async function press(name: string, clicks = 1) {
  const button = dom.body.find(
    (el) => el.tagName === "BUTTON" && (el.getAttribute("aria-label") ?? el.textContent) === name,
  )[0];
  expect(button, name).toBeDefined();
  await act(async () => {
    for (let i = 0; i < clicks; i++) dispatch(dom.body, button!, "click");
  });
}

function dialog() {
  return dom.body.find((el) => el.getAttribute("role") === "dialog")[0];
}

it("starts private discovery on demand and uses pagination even when an entire page fails proof", async () => {
  list.mockImplementation(({ before }: { before: number | null }) => ({
    data: before === null ? { records: [], next: 21 } : { records: [entry], next: null },
  }));
  await show();
  expect(list).not.toHaveBeenCalled();
  await press("Find records");
  expect(dom.body.textContent).toContain("No eligible records on this page.");
  await press("Next page");
  expect(list).toHaveBeenLastCalledWith({ before: 21 });
  expect(dom.body.textContent).toContain(entry.record);
  expect(dom.body.textContent).toContain("Archived on 11 Jun 2025");
  await press(review);
  expect(dialog()?.textContent).toContain("its change history and its search entry");
  expect(dialog()?.textContent).toContain("issued invoice, billed customer record");
  expect(dialog()?.textContent).toContain("Contact suppression stays in place");
  expect(dialog()?.textContent).toContain(
    "Backups made before cleanup may still contain the archived record",
  );
  expect(finish).not.toHaveBeenCalled();
  await press("Cancel");
  await press("Previous page");
  expect(list).toHaveBeenLastCalledWith({ before: null });
  expect(dialog()).toBeUndefined();
});

it("keeps the same review for a checkpoint retry even after the record disappears", async () => {
  finish
    .mockImplementationOnce(async () => {
      list.mockReturnValue({ data: { records: [], next: null } });
      throw { code: "conflict", get: () => "checkpoint", message: "Private engine detail" };
    })
    .mockResolvedValueOnce({ removed: false });
  await show();
  await press("Find records");
  await press(review);
  await press("Finish cleanup", 2);
  expect(finish.mock.calls).toEqual([[entry]]);
  expect(dom.body.textContent).not.toContain("Private engine detail");
  expect(dialog()?.textContent).toContain("clearing old copies");
  await press("Close");
  expect(dialog()).toBeUndefined();
  await press("Resume cleanup");
  await press("Retry database cleanup");
  expect(finish.mock.calls).toEqual([[entry], [entry]]);
  expect(dialog()).toBeUndefined();
  expect(dom.body.textContent).toContain("Database cleanup is complete.");
  expect(invalidate).toHaveBeenCalledWith({
    queryKey: ["playbooks.list_departing_client_erasures", "ws_studio"],
  });
});

it("requires a new review on conflict and discards a review when the workspace or owner access changes", async () => {
  finish.mockRejectedValueOnce({ code: "conflict", get: () => undefined });
  await show();
  await press("Find records");
  await press(review);
  await press("Finish cleanup");
  expect(dialog()?.textContent).toContain("could no longer verify");
  expect(dialog()?.textContent).not.toContain("Retry cleanup");
  await press("Refresh records");
  expect(dialog()).toBeUndefined();
  await press(review);
  session.workspace = "ws_other";
  await show();
  expect(dialog()).toBeUndefined();
  expect(dom.body.textContent).not.toContain(entry.record);
  await press("Find records");
  await press(review);
  await show(false);
  expect(dom.body.textContent).toBe("");
  const reads = list.mock.calls.length;
  session.supported = false;
  await show();
  expect(dom.body.textContent).toBe("");
  expect(list).toHaveBeenCalledTimes(reads);
  expect(finish).toHaveBeenCalledTimes(1);
});

it("discards the private review on connection denial even while the owner role is cached", async () => {
  await show();
  await press("Find records");
  await press(review);
  expect(dialog()?.textContent).toContain(entry.record);

  session.status = "denied";
  await show();
  expect(dom.body.textContent).not.toContain(entry.record);
  expect(dialog()).toBeUndefined();

  const reads = list.mock.calls.length;
  session.status = "online";
  await show();
  expect(dom.body.textContent).not.toContain(entry.record);
  expect(dialog()).toBeUndefined();
  expect(list).toHaveBeenCalledTimes(reads);
  expect(finish).not.toHaveBeenCalled();
  await press("Find records");
  expect(dom.body.textContent).toContain(entry.record);
});
