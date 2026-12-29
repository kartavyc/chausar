import { describe, expect, it, vi } from "vitest";
import { act, createElement, useState } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { Tooltip } from "radix-ui";
import type { ToolField, WorkflowProblem } from "@/contracts";
import {
  closestInput,
  inputProblems,
  inputShape,
  numberInput,
  readToolJson,
  toolInputFields,
  valueReference,
} from "@/features/workflows/tool-input-shape";
import { problemWords } from "@/features/workflows/tool-input-words";
import { TypedToolInput } from "@/features/workflows/typed-tool-input";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

describe("typed workflow tool inputs", () => {
  it("discovers a nested list item through local references and a nullable schema", () => {
    const root = {
      type: "object",
      properties: {
        key: { type: "string" },
        batch: { type: ["array", "null"], items: { $ref: "#/$defs/shop~1row~0" } },
      },
      $defs: {
        "shop/row~": {
          type: "object",
          required: ["count"],
          properties: {
            count: { type: "integer", description: "Units to reserve" },
            automatic: { type: "boolean" },
          },
        },
      },
    };
    const described: ToolField[] = [
      { name: "batch", label: "Batch", required: true, type: "a list", about: null, options: [] },
    ];
    const fields = toolInputFields(root, described, { key: "engine-key", legacy: false });
    expect(fields.map((f) => f.name)).toEqual(["batch", "legacy"]);
    const batch = inputShape(root, fields[0]!.schema);
    expect(batch).toMatchObject({ kind: "array", nullable: true });
    const row = inputShape(root, batch.item);
    expect(row.fields).toMatchObject([
      { name: "count", label: "Count", required: true, about: "Units to reserve" },
      { name: "automatic", label: "Automatic", required: false },
    ]);
    expect(inputShape(root, row.fields?.[0]?.schema)).toMatchObject({ kind: "integer" });
    expect(inputShape(root, row.fields?.[1]?.schema).choices).toEqual([true, false]);
  });

  it("keeps actual enum values and uses JSON for mixed shapes and unresolved references", () => {
    expect(inputShape({}, { oneOf: [{ enum: ["", "unset", 0, false] }, { type: "null" }] }).choices).toEqual([
      "",
      "unset",
      0,
      false,
      null,
    ]);
    expect(inputShape({}, { type: ["object", "string"], properties: { id: {} } }).kind).toBe("json");
    expect(inputShape({}, { prefixItems: [{ type: "string" }], type: "array" }).kind).toBe("json");
    expect(inputShape({}, { $ref: "https://example.test/schema" }).kind).toBe("json");
    const recursive = { $ref: "#" };
    expect(inputShape(recursive, recursive).kind).toBe("json");
  });

  it("routes validation by the exact index and key, with an ancestor fallback for formulas", () => {
    const problem = (field: string, severity: WorkflowProblem["severity"] = "error"): WorkflowProblem => ({
      node: "tool",
      field,
      severity,
      code: "wrong_type",
      message: "Invalid value",
      fix: "Use another value",
    });
    const paths = ["input.batch", "input.batch.1", "input.batch.11.count", "input.batch.1.count"];
    const list = [
      problem("input.batch.1.count"),
      problem("input.batch.11.count", "warning"),
      problem("input.batch.0.count"),
      problem("input.other"),
    ];
    const { byPath, rest } = inputProblems(list, paths);
    expect(byPath.get("input.batch.1.count")).toEqual([list[0]]);
    expect(byPath.get("input.batch.11.count")).toEqual([list[1]]);
    expect(byPath.get("input.batch")).toEqual([list[2]]);
    expect(rest).toEqual([list[3]]);
    expect(closestInput("input.batch.11.count", ["input.batch.1", "input.batch"])).toBe("input.batch");
  });

  it("preserves exact formulas, empty values and incomplete or oversized literals", () => {
    const ref = valueReference("nodes.source.output.batch");
    expect(readToolJson(ref)).toEqual({ value: ref });
    expect(readToolJson('{"count":"{{ nodes.source.output.count }}","label":""}')).toEqual({
      value: { count: "{{ nodes.source.output.count }}", label: "" },
    });
    expect(readToolJson("null")).toEqual({ value: null });
    expect(readToolJson('{"count":')).toBeUndefined();
    expect(readToolJson('{"count":1e400}')).toBeUndefined();
    expect(numberInput("12", "integer")).toBe(12);
    expect(numberInput("1.25", "number")).toBe(1.25);
    expect(numberInput("1.25", "integer")).toBe("1.25");
    expect(numberInput("9223372036854775807", "integer")).toBe("9223372036854775807");
    expect(numberInput(ref, "integer")).toBe(ref);
  });

  it.each(["Count", "Model"])("keeps focus on %s when the Clear count frame runs", async (target) => {
    const doc = new Document();
    doc.defaultView = { document: doc, HTMLIFrameElement: class {}, clearTimeout, setTimeout };
    const make = doc.createElement.bind(doc);
    doc.createElement = (tag) => {
      const el = make(tag);
      return Object.assign(el, { append: (text: string) => el.appendChild(doc.createTextNode(text)) });
    };
    const frames: Array<() => void> = [];
    vi.stubGlobal("document", doc);
    vi.stubGlobal("window", doc.defaultView);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("requestAnimationFrame", (run: () => void) => frames.push(run));
    const host = doc.createElement("div");
    doc.body.appendChild(host);
    const root = createRoot(host as unknown as HTMLElement);
    function Count() {
      const [value, setValue] = useState<unknown>(3);
      return createElement(TypedToolInput, {
        root: {},
        field: { name: "count", label: "Count", schema: { type: "integer" }, required: false },
        value,
        path: "input.count",
        drafts: new Map(),
        problems: [],
        onChange: setValue,
      });
    }
    try {
      await act(() => root.render(createElement(Tooltip.Provider, null, createElement(Count))));
      const field = host.find((el) => el.getAttribute("data-workflow-input") === "input.count")[0]!;
      const count = field.find((el) => el.getAttribute("role") === "textbox")[0]!;
      Object.assign(field, { querySelector: () => count });
      Object.assign(count, { closest: () => field });
      const model = doc.createElement("input");
      doc.body.appendChild(model);
      const clear = field.find((el) => el.getAttribute("aria-label") === "Clear Count")[0]!;
      clear.focus();
      await act(() => {
        dispatch(host, clear, "click");
      });
      expect(count.textContent).toBe("");
      expect(doc.activeElement).toBe(doc.body);
      if (target === "Model") model.focus();
      for (const frame of frames) frame();
      expect(doc.activeElement).toBe(target === "Model" ? model : count);
    } finally {
      await act(() => root.unmount());
      vi.unstubAllGlobals();
    }
  });

  it("renders nested controls and a Hindi type error beside the affected list item", () => {
    const before = prefs.get();
    prefs.set({ ...before, language: "hi" });
    try {
      const schema = {
        type: "array",
        items: { type: "object", required: ["count"], properties: { count: { type: "integer" } } },
      };
      const message = problemWords({
        field: "input.batch.1.count",
        node: "target",
        severity: "error",
        code: "wrong_type",
        message: "This input needs a whole number, but nodes.source.output.labels gives a list.",
        fix: "Choose a different value for this input.",
      });
      const html = renderToStaticMarkup(
        createElement(
          Tooltip.Provider,
          null,
          createElement(TypedToolInput, {
            root: schema,
            field: { name: "batch", label: "Batch", schema, required: true },
            value: [{ count: 2 }, { count: "{{ nodes.source.output.labels }}" }],
            path: "input.batch",
            drafts: new Map(),
            problems: [message],
            onChange: () => {},
          }),
        ),
      );
      expect(html).toContain(
        'data-workflow-input="input.batch.0.count" tabindex="-1" aria-label="Count" class=',
      );
      expect(html).toContain(
        'data-workflow-input="input.batch.1.count" tabindex="-1" aria-label="Count" aria-invalid="true"',
      );
      expect(html).toContain("इस इनपुट में एक पूर्ण संख्या चाहिए। nodes.source.output.labels से मिला मान एक सूची है।");
    } finally {
      prefs.set(before);
    }
  });
});
