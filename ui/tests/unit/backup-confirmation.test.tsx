import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { Backups } from "@/features/settings/backups";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const { confirm, restore, now } = vi.hoisted(() => ({ confirm: vi.fn(), restore: vi.fn(), now: Date.now() }));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: () => true,
  useAction: (name: string) => ({ mutate: name === "backups.restore" ? restore : vi.fn() }),
  useOp: (name: string) => ({
    data: {
      "backups.list": { backups: [{ id: "earlier", created_at: now - 2000, files: 1, bytes: 1024 }] },
      "backups.since": { changes: 2, by_topic: [] },
      "backups.restored": { last: { ok: true, at: now, from_created_at: now - 2000, before: "before" } },
    }[name],
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  confirm,
  useNow: () => now,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
  confirm.mockReset();
  restore.mockClear();
});

it.each([
  {
    language: "en" as const,
    bringBack: "Bring this back",
    goBack: "Go back to how it was",
    loss: "permanently deletes saved browser sign-ins across all workspaces",
    recovery: "Backups cannot recover them.",
    reenter: "enter the usernames and passwords again",
  },
  {
    language: "hi" as const,
    bringBack: "इसे वापस लाएँ",
    goBack: "पहले जैसा कर दें",
    loss: "सभी कार्यस्थानों से सहेजे गए ब्राउज़र साइन-इन हमेशा के लिए मिट जाएँगे",
    recovery: "उन्हें बैकअप से वापस नहीं लाया जा सकता।",
    reenter: "उपयोगकर्ता नाम और पासवर्ड फिर से भरने होंगे",
  },
])("warns about permanent loss before restoring or going back in $language", async (words) => {
  prefs.set({ ...original, language: words.language });
  const dom = new Document();
  dom.defaultView = { HTMLIFrameElement: class {}, document: dom };
  vi.stubGlobal("window", dom.defaultView);
  vi.stubGlobal("document", dom);
  vi.stubGlobal("localStorage", { getItem: () => null });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot(dom.body as never);
  const client = new QueryClient();
  confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(false).mockResolvedValue(true);

  async function click(match: (button: Element) => boolean) {
    const [button] = dom.body.find((node) => node.tagName === "BUTTON" && match(node));
    expect(button).toBeDefined();
    await act(async () => void dispatch(dom.body, button!, "click"));
  }

  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Backups />
        </QueryClientProvider>,
      ),
    );
    await click((button) => button.getAttribute("data-row") !== null);
    await click((button) => button.textContent === words.bringBack);
    await click((button) => button.textContent === words.goBack);
    expect(restore).not.toHaveBeenCalled();
    expect(confirm).toHaveBeenCalledTimes(2);
    for (const [{ about, danger }] of confirm.mock.calls) {
      expect(danger).toBe(true);
      expect(about).toContain(words.loss);
      expect(about).toContain(words.recovery);
      expect(about).toContain(words.reenter);
    }
    await click((button) => button.textContent === words.bringBack);
    await click((button) => button.textContent === words.goBack);
    expect(restore).toHaveBeenNthCalledWith(1, { id: "earlier" }, { onSuccess: expect.any(Function) });
    expect(restore).toHaveBeenNthCalledWith(2, { id: "before" });
  } finally {
    await act(async () => root.unmount());
  }
});
