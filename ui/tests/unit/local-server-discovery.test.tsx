import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { LocalServerDiscovery, useLocalServerDiscovery } from "@/features/ai/local-server-discovery";

const session = vi.hoisted(() => ({
  host: true,
  supported: true,
  online: true,
  url: "http://127.0.0.1:43111",
  mutate: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useHas: () => session.supported,
  useStatus: () => ({ state: session.online ? "online" : "connecting" }),
  useOp: () => ({ data: { host_owner: session.host } }),
  useCurrentServer: () => ({ url: session.url }),
  useAction: () => ({ mutate: session.mutate }),
}));
vi.mock("@/features/ai/accounts", () => ({ ScopeNote: () => null }));
vi.mock("@/i18n", () => ({ t: (text: string) => text }));
vi.mock("@/kit", () => ({
  Button: ({ children }: { children: ReactNode }) => <button type="button">{children}</button>,
  Dialog: ({
    title,
    about,
    actions,
    children,
  }: {
    title: string;
    about: string;
    actions: ReactNode;
    children: ReactNode;
  }) => (
    <section role="dialog" aria-label={title}>
      {about}
      {children}
      {actions}
    </section>
  ),
  ErrorNote: () => null,
  Field: () => null,
  Input: () => null,
  Select: () => null,
  toast: vi.fn(),
}));

function Offer() {
  return useLocalServerDiscovery() ? <p>Discovery available</p> : null;
}

afterEach(() => {
  vi.unstubAllGlobals();
  Object.assign(session, { host: true, online: true, supported: true, url: "http://127.0.0.1:43111" });
});

it("offers discovery only on the supported desktop's own engine for its host owner", () => {
  const view = () => renderToStaticMarkup(<Offer />);
  expect(view()).toBe("");
  vi.stubGlobal("window", { __CHAUSAR__: { url: session.url } });
  expect(view()).toContain("Discovery available");
  for (const change of [
    { host: false },
    { online: false },
    { supported: false },
    { url: "http://127.0.0.1:43112" },
  ]) {
    const before = { ...session };
    Object.assign(session, change);
    expect(view()).toBe("");
    Object.assign(session, before);
  }
});

it("waits for an explicit check before offering any test or sending a request", () => {
  const html = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <LocalServerDiscovery close={vi.fn()} manual={vi.fn()} />
    </QueryClientProvider>,
  );
  expect(html).toContain("Check local addresses");
  expect(html).toContain("Ollama and LM Studio on this computer");
  expect(html).not.toContain("Add and test");
  expect(session.mutate).not.toHaveBeenCalled();
});
