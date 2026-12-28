import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { AcpRegistry, AcpReview, RegistryDialog } from "@/features/ai/acp-registry";

const session = vi.hoisted(() => ({
  url: "http://127.0.0.1:43111",
  host: true,
  available: true,
  online: true,
  mutate: vi.fn(),
  language: "en",
}));
vi.mock("@/engine", () => ({
  useHasAll: () => session.available,
  useOp: () => ({ data: { host_owner: session.host } }),
  useStatus: () => ({ state: session.online ? "online" : "offline" }),
  useCurrentServer: () => ({ url: session.url }),
  useAction: () => ({ mutate: session.mutate }),
}));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => ({ language: session.language }) } }));
vi.mock("@/kit", () => ({
  Button: ({ children }: { children: ReactNode }) => <button>{children}</button>,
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
    <section>
      {title}
      {about}
      {children}
      {actions}
    </section>
  ),
  Field: () => null,
  Input: () => null,
  Select: () => null,
  ErrorNote: () => null,
  toast: vi.fn(),
}));

afterEach(() => {
  vi.unstubAllGlobals();
  Object.assign(session, { host: true, available: true, online: true, language: "en" });
  session.mutate.mockClear();
});

const entry = {
  id: "fixture",
  name: "Fixture",
  version: "1.2.3",
  target: "darwin-aarch64",
  installed: false,
  provider_id: null,
  packages: ["npx fixture@1.2.3"],
  revision: "ab".repeat(32),
  download: {
    archive: "https://github.com/sample/fixture/releases/download/v1/agent.tar.gz",
    command: "bin/fixture",
    args: ["--acp"],
    sha256: "cd".repeat(32),
  },
};

it("offers the registry only to the online desktop host owner", () => {
  const view = () => renderToStaticMarkup(<AcpRegistry />);
  expect(view()).toBe("");
  vi.stubGlobal("window", { __CHAUSAR__: { url: session.url } });
  expect(view()).toContain("Browse ACP programs");
  for (const key of ["host", "online", "available"] as const) {
    session[key] = false;
    expect(view()).toBe("");
    session[key] = true;
  }
  vi.stubGlobal("window", { __CHAUSAR__: { url: "http://127.0.0.1:43112" } });
  expect(view()).toBe("");
  expect(session.mutate).not.toHaveBeenCalled();
});

it("does not fetch on opening and requires a selection before installation", () => {
  const html = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <RegistryDialog close={vi.fn()} />
    </QueryClientProvider>,
  );
  expect(html).toContain("Load catalog");
  expect(html).not.toContain("Install without starting");
  expect(session.mutate).not.toHaveBeenCalled();
});

it("shows the release, executable and integrity review as inert text in both languages", () => {
  for (const language of ["en", "hi"]) {
    session.language = language;
    const html = renderToStaticMarkup(<AcpReview entry={entry} />);
    for (const detail of [
      "1.2.3",
      entry.target,
      entry.download.archive,
      entry.download.sha256,
      "bin/fixture --acp",
      "ACP · fixture",
      language === "hi" ? "भरोसेमंद" : "publisher",
    ])
      expect(html).toContain(detail);
    expect(html).not.toContain("href=");
    expect(html).not.toContain("npx");
  }
});

it("separates a detected program from a manual-only package", () => {
  const found = renderToStaticMarkup(
    <AcpReview entry={{ ...entry, provider_id: "provider_fixture", installed: true, download: null }} />,
  );
  expect(found).toContain("A copy was found");
  expect(found).not.toContain(entry.download.archive);
  const manual = renderToStaticMarkup(<AcpReview entry={{ ...entry, download: null }} />);
  expect(manual).toContain("No supported download");
  expect(manual).toContain("npx fixture@1.2.3");
  expect(manual).not.toContain("<button");
});
