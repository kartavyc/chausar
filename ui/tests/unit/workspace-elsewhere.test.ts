import { afterEach, expect, it, vi } from "vitest";
import type { Me, Workspace } from "@/contracts";
import { Engine } from "@/engine";
import { findCreated, mayCreateOn } from "@/features/workspaces/elsewhere";

afterEach(() => vi.restoreAllMocks());

function computer(me: Me, operations = ["workspaces.create"]) {
  const engine = new Engine({ url: "http://127.0.0.1:3", token: "fixture" });
  const rpc = vi.spyOn(engine, "call").mockImplementation(async (op) => {
    if (op === "people.me") return me as never;
    if (op === "system.operations") return operations.map((name) => ({ name })) as never;
    throw Error(op);
  });
  return { engine, rpc };
}

it("offers creation only where that computer says this device may", async () => {
  const signal = new AbortController().signal;
  await expect(mayCreateOn(computer({ role: "owner" }).engine, signal)).resolves.toBe(true);
  for (const role of ["member", "viewer"] as const) {
    const limited = computer({ role, workspaces: ["ws_shared"], may: ["workspaces.list"] });
    await expect(mayCreateOn(limited.engine, signal)).resolves.toBe(false);
    expect(limited.rpc.mock.calls.map(([op]) => op)).toEqual(["people.me", "system.operations"]);
  }
  // An older engine without the operation offers nothing, whatever the role.
  await expect(mayCreateOn(computer({ role: "owner" }, []).engine, signal)).resolves.toBe(false);
});

it("recovers a lost answer only from a new workspace with the same name and kind", () => {
  const space = (id: string, more: Partial<Workspace> = {}) =>
    ({ id, name: "Studio", kind: "business", state: "active", ...more }) as Workspace;
  const asked = { name: "Studio", kind: "business" as const, before: ["ws_old"] };
  const others = [
    space("ws_old"),
    space("ws_personal", { kind: "personal" }),
    space("ws_name", { name: "Studio 2" }),
    space("ws_gone", { state: "archived" }),
  ];
  expect(findCreated(others, asked)).toBeUndefined();
  expect(findCreated([...others, space("ws_new")], asked)?.id).toBe("ws_new");
});
