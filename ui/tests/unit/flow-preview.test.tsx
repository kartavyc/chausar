import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { FlowPreview } from "@/features/chat/flow-preview";

const render = (source: string) => renderToStaticMarkup(<FlowPreview source={source} />);

describe("chat flow previews", () => {
  it("keeps decisions, both branch captions and a return path", () => {
    const html = render(`%% harmless comment
flowchart TD
  Start([Open request]) --> check{Ready?}
  check -->|Yes| send["Send draft"]
  check -- No --> review(Review)
  review --> check`);
    expect(html).toContain('aria-label="Flow diagram"');
    expect(html).toContain("Yes · Ready? goes to Send draft");
    expect(html).toContain("No · Ready? goes to Review");
    expect(html).toContain("Review goes to Ready?");
    expect(html.match(/<polygon /g)).toHaveLength(4);
    expect(html).not.toMatch(/NaN|Infinity/);
  });

  it("gives each long branch label enough space", () => {
    const html = render(
      "graph TD; A{Pass?} -- Ready for sign-off --> End[Done]; A -- Needs corrections --> Fix",
    );
    const labels = Array.from(
      html.matchAll(/translate\(([\d.]+) [\d.]+\)"[^>]*><rect[^>]*width="([\d.]+)"[^>]*rx="6"/g),
      (m) => ({ x: Number(m[1]), r: Number(m[2]) / 2 }),
    );
    const [left, right] = labels;
    if (!left || !right) throw new Error("Missing captions");
    expect(left.x + left.r).toBeLessThan(right.x - right.r);
  });

  it.each(["TD", "TB", "BT", "LR", "RL"])("points simple arrows in %s direction", (direction) => {
    const html = render("graph " + direction + "; A-->B-->C; B[Ready]; C((Done))");
    const [x, y] = Array.from(
      html.matchAll(/<polygon points="([\d.]+),([\d.]+)/g),
      (m) => [Number(m[1]), Number(m[2])] as const,
    );
    expect(html).toContain("A goes to Ready");
    expect(html).toContain("Ready goes to Done");
    if (!x || !y) throw new Error("Missing arrows");
    if (direction === "LR" || direction === "RL") {
      expect(x[1]).toBe(y[1]);
      expect(x[0] < y[0]).toBe(direction === "LR");
    } else {
      expect(x[0]).toBe(y[0]);
      expect(x[1] < y[1]).toBe(direction !== "BT");
    }
  });

  it("treats Unicode, special object names and punctuation as plain text", () => {
    const html = render("flowchart LR; __proto__[जाँच और समीक्षा] --> constructor[Sales & support]");
    expect(html).toContain("जाँच और समीक्षा goes to Sales &amp; support");
    expect(html).not.toMatch(/<a\s|<foreignObject|href=|<image|<script/);
  });

  it.each([
    "sequenceDiagram; A->>B: hello",
    "flowchart LR; A -->",
    "graph TD; A[One] --> B; A[Two] --> C",
    "graph TD; A --> B; click B https://invalid",
    "graph TD; A --> B; style B fill:red",
    "graph TD; A[<img onerror=alert(1)>] --> B",
    "graph TD; A -->|<script>| B",
    "%%{init: {}}%%\ngraph TD; A --> B",
    "graph TD; A --> B; subgraph Z; B --> C; end",
    "graph TD; " + Array.from({ length: 25 }, (_, i) => "N" + i).join("-->"),
    "graph LR; %%" + "A".repeat(6000),
  ])("rejects an entire unsupported or oversized diagram (%#)", (source) => {
    const html = render(source);
    expect(html).toContain("Open Source");
    expect(html).not.toMatch(/<svg|<script|<img|https:|onerror/);
  });
});
