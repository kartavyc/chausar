import { renderToStaticMarkup } from "react-dom/server";
import { type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { Provider } from "@/contracts";
import { InstalledPrograms, mightFindProgram } from "@/features/ai/installed-programs";
import { prefs } from "@/kit/prefs";

const access = vi.hoisted(() => ({ has: true, canConnect: true }));
vi.mock("@/engine", () => ({ useHas: () => access.has }));
vi.mock("@/features/ai/where", () => ({ useMayConnectAI: () => access.canConnect }));
vi.mock("@/shell/router", () => ({
  Link: ({ children, to }: { children: ReactNode; to: string }) => <a href={to}>{children}</a>,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  access.has = true;
  access.canConnect = true;
});

function program(overrides: Partial<Provider> = {}): Provider {
  return {
    id: "studio",
    name: "Studio AI",
    kind: "program",
    state: "off",
    connected: false,
    default: false,
    custom: false,
    models: [],
    limits: [],
    ...overrides,
  };
}

it("reopens the cached model list for missing or outdated built-in programs", () => {
  const install = { kind: "install", label: "Install Studio AI" } as const;
  expect(mightFindProgram(program({ state: "not_installed" }))).toBe(true);
  expect(mightFindProgram(program({ state: "unhealthy", fix: install }))).toBe(true);
  expect(mightFindProgram(program({ state: "unhealthy", fix: { ...install, kind: "test" } }))).toBe(false);
  expect(mightFindProgram(program({ state: "not_installed", custom: true }))).toBe(false);
  expect(mightFindProgram(program({ state: "not_installed", kind: "local" }))).toBe(false);
});

it("links a detected program to owner setup, with Hindi status and no model choice", () => {
  const list = [
    program(),
    program({ id: "paused", name: "Paused AI", reason: "You switched it off." }),
    program({ id: "ready", name: "Ready AI", state: "ready", connected: true }),
  ];
  const view = () => renderToStaticMarkup(<InstalledPrograms list={list} />);
  const en = view();
  expect(en).toContain('role="status"');
  expect(en).toContain("Connect it before choosing a model.");
  expect(en).toContain('href="/settings/ai?program=studio"');
  expect(en).not.toContain("Paused AI");
  expect(en).not.toContain("Ready AI");
  expect(en).not.toContain("<button");
  prefs.set({ ...original, language: "hi" });
  expect(view()).toContain("मॉडल चुनने से पहले इसे कनेक्ट करें।");
  access.canConnect = false;
  expect(view()).toBe("");
  access.canConnect = true;
  access.has = false;
  expect(view()).toBe("");
});
