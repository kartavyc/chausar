import { afterEach, expect, it, vi } from "vitest";
import { Engine, EngineError } from "@/engine";
import { createProject, identifyProject } from "@/features/app-studio/projects";
import { checkRuntimeSupport } from "@/features/app-studio/runner";
import { STARTERS } from "@/features/app-studio/starters";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(() => original));

function folder(runtime?: string, slug = "orders", marker = false) {
  const engine = new Engine({ url: "ws://localhost", token: "fixture" });
  const call = vi.spyOn(engine, "call");
  const file = {
    workspace_id: "shop",
    state: "live" as const,
    updated_at: 42,
    path: "App Studio/orders/project.godot",
  };
  const missing = new EngineError({ code: "not_found", message: "Absent" });
  if (marker) call.mockResolvedValueOnce(file);
  else call.mockRejectedValueOnce(missing);
  if (runtime)
    call.mockResolvedValueOnce({
      file: { ...file, path: "App Studio/orders/project.json" },
      text: JSON.stringify({
        schemaVersion: 1,
        name: "Orders",
        slug,
        runtime,
        runtimeName: "Something else",
        conversationId: "project-chat",
      }),
    });
  else call.mockRejectedValueOnce(missing);
  return { engine, call };
}

it("recognizes a root project.godot file without reading it or requiring a blueprint", async () => {
  const { engine, call } = folder(undefined, "orders", true);
  const found = await identifyProject(engine, "shop", "orders");
  expect(found.meta).toMatchObject({
    slug: "orders",
    name: "orders",
    runtime: "godot",
    updatedAt: 42,
    conversationId: "",
  });
  expect(found.metaFile).toBeNull();
  expect(call.mock.calls).toEqual([
    ["files.get", { path: "App Studio/orders/project.godot" }, { workspace: "shop" }],
    ["files.read", { path: "App Studio/orders/project.json" }, { workspace: "shop" }],
  ]);
});

it("does not create a starter over an imported folder", async () => {
  const { engine, call } = folder(undefined, "orders", true);
  await expect(
    createProject(
      engine,
      "shop",
      { slug: "orders", name: "Orders", starter: STARTERS[0]!, description: "" },
      { current: null },
    ),
  ).rejects.toThrow("already exists");
  expect(call).toHaveBeenCalledTimes(1);
});

it.each(["en", "hi"] as const)(
  "gives a specific next step in %s and never claims an installation check",
  async (language) => {
    prefs.set((p) => ({ ...p, language }));
    for (const [runtime, marker] of [
      ["declarative", true],
      ["godot", false],
      ["external", false],
    ] as const) {
      const { engine } = folder(runtime, "orders", marker);
      const { meta } = await identifyProject(engine, "shop", "orders");
      const support = checkRuntimeSupport(meta);
      if (support.supported) throw new Error("unexpected runtime");
      expect(support.reason).toContain(language === "hi" ? "कोई जाँच नहीं चली" : "No test ran");
      expect(support.reason).not.toMatch(/install|स्थापित/i);
      if (runtime === "external") {
        expect(support.recovery).toContain(language === "hi" ? "अपने ऐप" : "its own app");
      } else {
        expect(support.runtime).toBe("Godot");
        expect(support.recovery).toContain(language === "hi" ? "Godot में खोलें" : "in Godot");
      }
    }
  },
);

it("rejects copied metadata and unknown formats, even beside a local app", async () => {
  await expect(identifyProject(folder("declarative", "other").engine, "shop", "orders")).rejects.toThrow(
    "copy",
  );
  await expect(identifyProject(folder("unknown").engine, "shop", "orders")).rejects.toThrow("project.json");
  const { engine, call } = folder();
  await expect(identifyProject(engine, "shop", "../orders")).rejects.toThrow();
  expect(call).not.toHaveBeenCalled();
});
