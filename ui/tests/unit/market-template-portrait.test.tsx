import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { AgentTemplateParts, type useAgentTemplateParts } from "@/features/market/agent-template-parts";
import { TemplatePortrait, useTemplatePortrait } from "@/features/market/template-portrait";
import { prefs } from "@/kit/prefs";

vi.mock("@/features/agents/use-agents", () => ({ Face: () => null }));
vi.mock("@/kit", async (load) => ({ ...(await load<typeof import("@/kit")>()), Load: () => null }));

afterEach(() => {
  vi.unstubAllGlobals();
  prefs.set({ ...prefs.get(), language: "en" });
});

it("defaults to private and only checks the chosen revision of an existing picture", () => {
  function choices(portrait?: string, selected?: string) {
    const options = { agent: { portrait } } as ReturnType<typeof useAgentTemplateParts>;
    return renderToStaticMarkup(
      <AgentTemplateParts options={options} selection={{ portrait_revision: selected }} onChange={vi.fn()} />,
    );
  }
  expect(choices()).toBe("");
  expect(choices("first")).toContain("Include this agent’s picture");
  expect(choices("first")).not.toContain('checked=""');
  expect(choices("first", "first")).toContain('checked=""');
  expect(choices("next", "first")).not.toContain('checked=""');
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(choices("next")).toContain("इस एजेंट की तस्वीर शामिल करें");
});

function Review({ pixels, expected = false }: { pixels?: unknown; expected?: boolean }) {
  const src = useTemplatePortrait("agent", { "portrait.rgba": pixels }, expected);
  return <TemplatePortrait src={src} />;
}

it("renders only a local PNG from the reviewed square and keeps unsafe sources out of markup", () => {
  const data = new Uint8ClampedArray(96 * 96 * 4);
  const canvas = {
    toDataURL: vi.fn(() => "data:image/png;base64,cGl4ZWxz"),
    getContext: () => ({ canvas, createImageData: () => ({ data }), putImageData: vi.fn() }),
  };
  vi.stubGlobal("document", { createElement: () => canvas });
  expect(renderToStaticMarkup(<Review />)).toBe("");
  expect(renderToStaticMarkup(<Review expected />)).toContain('role="alert"');
  for (const pixels of [
    "file:local",
    "https://example.invalid",
    "<svg/>",
    "zz".repeat(data.length),
    "00".repeat(data.length),
  ]) {
    const html = renderToStaticMarkup(<Review pixels={pixels} />);
    expect(html).toContain('role="alert"');
    expect(html).not.toContain("<img");
    expect(html).not.toContain(pixels);
  }
  expect(canvas.toDataURL).not.toHaveBeenCalled();
  const html = renderToStaticMarkup(<Review pixels={"22aabbff".repeat(96 * 96)} />);
  expect(canvas.toDataURL).toHaveBeenCalledWith("image/png");
  expect(Array.from(data.slice(-4))).toEqual([34, 170, 187, 255]);
  expect(html).toContain('src="data:image/png;base64,cGl4ZWxz"');
  expect(html).toContain("This picture is included with the agent.");
});
