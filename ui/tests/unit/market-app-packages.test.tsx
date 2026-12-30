import { act } from "react";
import { createRoot } from "react-dom/client";
import { dispatch, Document } from "./fake-dom";
import { appMatches, directoryPackage, AppPackageChoice } from "@/features/market/app-companions";
import { guides } from "@/features/market/app-catalog";
import type { Detail, Listing } from "@/features/market/words";
import { PackageReview } from "@/features/market/package-review";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { AppInstalls, AppPackages } from "@/features/market/app-packages";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({ busy: false, action: vi.fn(), open: vi.fn() }));
vi.mock("@/shell/panel", () => ({ openPanel: state.open }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: (op: string) => ({
    data:
      op === "market.app_installs"
        ? [
            {
              installation: "mkp_1",
              title: "Paperwork",
              total: 2,
              saved: ["Notes"],
              revision: "r1",
              busy: state.busy,
            },
          ]
        : op === "market.sources"
          ? [
              {
                id: "src_a",
                kind: "address",
                title: "Cedar",
                problem: "That address did not answer.",
                read_at: 12345,
              },
            ]
          : {
              items: [
                {
                  id: "notes",
                  kind: "mcp",
                  version: "1.0.0",
                  title: "Paperwork",
                  source: { kind: "address", title: "Cedar", id: "src_a" },
                  publisher: { name: "Leaf" },
                  identity: { kind: "unsigned" },
                  companion_skills: ["meeting-notes"],
                  app_review: {
                    content: "a".repeat(64),
                    skills: [
                      {
                        id: "meeting-notes",
                        title: "Workshop minutes",
                        summary: "Review receipts <img src='https://outside.invalid'>",
                        version: "1.3.0",
                        status: "update",
                      },
                    ],
                  },
                },
              ],
            },
  }),
  useAction: () => ({ mutate: state.action }),
}));
vi.mock("@/features/market/updates", async (load) => ({
  ...(await load<typeof import("@/features/market/updates")>()),
  useRefreshCatalog: () => state.action,
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => true }));
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  Link: "a",
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Time: () => <time>12:00</time>,
  Button: "button",
}));
const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  state.busy = false;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});
it.each([
  ["en", "last saved list", "Undo installation"],
  ["hi", "सहेजी गई सूची", "इंस्टॉलेशन वापस लें"],
] as const)("shows cached matches and recovery without taking an action in %s", (language, saved, undo) => {
  prefs.set({ ...initial, language });
  const apps = renderToStaticMarkup(<AppPackages query="meeting" />);
  expect(apps).toContain(saved);
  expect(apps).toContain("Paperwork");
  expect(renderToStaticMarkup(<AppPackages query="other" />)).not.toContain("Paperwork");
  const interrupted = renderToStaticMarkup(<AppInstalls />);
  expect(interrupted).toContain(undo);
  expect(interrupted).toContain('aria-valuenow="50"');
  state.busy = true;
  expect(renderToStaticMarkup(<AppInstalls />)).not.toContain(undo);
  expect(state.action).not.toHaveBeenCalled();
});

const listing = {
  id: "stripe",
  kind: "mcp",
  title: "Stripe",
  summary: "Look up a payment.",
  version: "1.1.0",
  licence: "MIT",
  category: "money",
  publisher: { id: "chausar", name: "Chausar" },
  identity: { kind: "built_in" },
  source: { kind: "chausar", id: "chausar", title: "Comes with Chausar" },
  companion_skills: ["payment-match"],
  app_review: {
    content: "b".repeat(64),
    skills: [
      {
        id: "payment-match",
        title: "Payment matching",
        description:
          "Use when a payment has arrived and the owner needs to identify the right invoice or determine why it remains unmatched.",
        summary: "Compares incoming payments with open invoices and flags uncertain matches.",
        version: "1.0.0",
        status: "new",
      },
    ],
  },
} satisfies Listing;

it("only offers the included package on its exact directory route, even with a namesake", () => {
  const copy: Listing = {
    ...listing,
    source: { ...listing.source, id: "msr_other", kind: "address" },
    identity: { kind: "unsigned" },
  };
  const stripe = guides().find((g) => g.id === "stripe")!;
  expect(directoryPackage(stripe.id, stripe.url, [copy, listing])).toBe(listing);
  expect(directoryPackage(stripe.id, stripe.url, [copy])).toBeUndefined();
  expect(directoryPackage(stripe.id, stripe.url + "/different", [listing])).toBeUndefined();
  expect(directoryPackage("notion", stripe.url, [listing])).toBeUndefined();
  prefs.set({ ...initial, language: "hi" });
  expect(appMatches(listing, ["बिलों", "मिलान"])).toBe(true);
  expect(appMatches(listing, ["पैसा", "क्यों"])).toBe(true);
  expect(appMatches(copy, ["पैसा", "क्यों"])).toBe(false);
  expect(appMatches(copy, ["बिलों", "मिलान"])).toBe(false);
  const html = renderToStaticMarkup(<AppPackageChoice x={listing} />);
  expect(html).toContain("भुगतान का मिलान");
  expect(html).toContain("खुले बिलों");
  expect(state.action).not.toHaveBeenCalled();
});

it.each([
  ["en", "Skill update available"],
  ["hi", "कौशल का नया संस्करण उपलब्ध है"],
] as const)(
  "uses the exact source and reviewed content when a skill description matches in %s",
  async (language, status) => {
    prefs.set({ ...initial, language });
    const doc = new Document();
    doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("document", doc);
    vi.stubGlobal("window", doc.defaultView);
    const host = doc.createElement("div");
    doc.body.appendChild(host);
    const root = createRoot(host as unknown as HTMLElement);
    try {
      await act(() => root.render(<AppPackages query="paperwork receipts" />));
      const button = host.find(
        (el) => el.tagName === "BUTTON" && el.textContent.includes("Workshop minutes"),
      )[0]!;
      expect(button.textContent).toContain(status);
      expect(host.find((el) => el.tagName === "IMG")).toHaveLength(0);
      expect(state.open).not.toHaveBeenCalled();
      await act(() => dispatch(host, button, "click", { button: 0 }));
      expect(state.open).toHaveBeenCalledExactlyOnceWith(
        "package",
        "review/" + "a".repeat(64) + "/mcp/notes@src_a",
      );
      expect(state.action).not.toHaveBeenCalled();
    } finally {
      await act(() => root.unmount());
    }
  },
);

it("keeps outside skill instructions inert and opens only the reviewed update from the app source", async () => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const content = "f".repeat(64);
  const part = {
    kind: "skill",
    id: "payment-match",
    title: "Shop slips",
    version: "2.0.0",
    identity: { kind: "unsigned" },
    files: [{ path: "SKILL.md" }],
  };
  const review = (status: string, source = "src_a") =>
    ({
      ...listing,
      source: { id: "src_a", kind: "address", title: "Workshop" },
      identity: { kind: "unsigned" },
      files: [],
      parts: [part],
      app_review: {
        content: listing.app_review.content,
        skills: [
          { ...part, status, summary: "A local checklist", description: "Check slips <img src='remote'>" },
        ],
      },
      about: {
        parts: {
          "skill/payment-match": {
            source,
            content,
            files: { "SKILL.md": "[sign in](https://example.invalid) <script>doIt()</script>" },
          },
        },
      },
    }) as unknown as Detail;
  try {
    await act(() => root.render(<PackageReview d={review("new")} links />));
    expect(host.textContent).toContain("Check slips <img");
    expect(host.textContent).toContain("<script>doIt()");
    expect(host.find((el) => ["IMG", "SCRIPT", "A", "BUTTON"].includes(el.tagName))).toHaveLength(0);
    await act(() => root.render(<PackageReview d={review("update", "src_b")} links />));
    expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
    await act(() => root.render(<PackageReview d={review("update")} links />));
    const button = host.find((el) => el.tagName === "BUTTON")[0]!;
    await act(() => dispatch(host, button, "click", { button: 0 }));
    expect(state.open).toHaveBeenCalledExactlyOnceWith(
      "package",
      "review/" + content + "/skill/payment-match@src_a",
    );
    expect(state.action).not.toHaveBeenCalled();
  } finally {
    await act(() => root.unmount());
  }
});
