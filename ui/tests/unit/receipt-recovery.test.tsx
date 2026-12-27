import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { Settle } from "@/features/activity/settle";

const { owner, mutate, panel, buttons } = vi.hoisted(() => ({
  owner: vi.fn<() => boolean | undefined>(),
  mutate: vi.fn(),
  panel: vi.fn(),
  buttons: new Map<string, () => void>(),
}));
vi.mock("@/shell/role", () => ({ useOwner: owner }));
vi.mock("@/shell/panel", () => ({ openPanel: panel }));
vi.mock("@/engine", () => ({ useAction: () => ({ mutate }) }));
vi.mock("@/i18n", () => ({ t: (s: string) => s }));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => {
    buttons.set(String(children), onClick);
    return <button>{children}</button>;
  },
}));

const receipt = { id: "r1", tool: "careers.application_submit", state: "uncertain" as const, attempts: 3 };
function show(key: string, role: boolean | undefined = true) {
  buttons.clear();
  owner.mockReturnValue(role);
  return renderToStaticMarkup(<Settle receipt={{ ...receipt, key }} />);
}

it("asks the employer for proof and never invites an owner guess", () => {
  show("verified:application:a1:fingerprint");
  expect([...buttons.keys()]).toEqual(["Check application status"]);
  buttons.get("Check application status")!();
  expect(panel).toHaveBeenCalledWith("job-application", "a1");
  expect(mutate).not.toHaveBeenCalled();
  show("verified:application:a1:");
  expect(buttons.size).toBe(0);
  show("verified:other:a1:fingerprint");
  expect(buttons.size).toBe(0);
});

it("waits for owner permissions and binds manual decisions to the displayed attempt", () => {
  const key = "application:a1:fingerprint";
  owner.mockReturnValue(undefined);
  expect(renderToStaticMarkup(<Settle receipt={{ ...receipt, key }} />)).toBe("");
  for (const k of [key, "verified:" + key]) {
    expect(show(k, false)).toContain("Only the owner");
    expect(buttons.size).toBe(0);
  }
  show(key);
  buttons.get("No, it did not")!();
  expect(mutate).toHaveBeenCalledWith({ id: "r1", happened: false, attempt: 3 });
  expect(renderToStaticMarkup(<Settle receipt={{ ...receipt, key, state: "confirmed" }} />)).toBe("");
});
