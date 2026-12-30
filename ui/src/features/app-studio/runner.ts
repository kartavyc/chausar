/**
 * Bounded, deterministic local interaction tester for declarative App Studio previews.
 * Ties every observation to a specific project slug, file version and content hash.
 * Reports unsupported external runtimes (such as Godot) cleanly without faking results.
 */
import { t } from "@/i18n";
import {
  acceptsText,
  buttonAction,
  counterAction,
  inputLimit,
  listInput,
  selectedOption,
  visibleItems,
} from "./controls";
import { validStep } from "./validation";
import {
  type AppBlock,
  type AppBlueprint,
  type AppState,
  type MetricBlock,
  type InteractionCheck,
  MAX_CHECK_STEPS,
  type ProjectMeta,
  type TestAssertion,
  type TestStep,
  applyPreviewAction,
  computeMetricValue,
  createInitialState,
} from "./model";

export const MAX_TEST_DURATION_MS = 2_000;

export type RuntimeSupport =
  { supported: true } | { supported: false; runtime: string; reason: string; recovery: string };

export function checkRuntimeSupport(meta: Pick<ProjectMeta, "runtime" | "runtimeName">): RuntimeSupport {
  if (meta.runtime === "declarative") return { supported: true };
  const runtime = meta.runtime === "godot" ? "Godot" : meta.runtimeName?.trim() || t("External runtime");
  return {
    supported: false,
    runtime,
    reason:
      meta.runtime === "godot"
        ? t("Godot is unavailable in App Studio. No test ran.")
        : t("App Studio cannot test this kind of project. No test ran."),
    recovery:
      meta.runtime === "godot"
        ? t("Open this project in Godot to try it.")
        : t("Open this project in its own app to try it."),
  };
}

export type StepLog = {
  index: number;
  kind: TestStep["kind"];
  blockId: string;
  ok: boolean;
  summary: string;
};

export type AssertionResult = {
  label: string;
  expected: string;
  actual: string;
  passed: boolean;
};

export type CheckRunResult = {
  checkId: string;
  checkName: string;
  passed: boolean;
  timedOut: boolean;
  limit: "steps" | "time" | null;
  durationMs: number;
  build: {
    slug: string;
    version: number;
    sha256: string;
  };
  steps: StepLog[];
  assertions: AssertionResult[];
  finalState: AppState;
};

function findBlock(bp: AppBlueprint, id: string): AppBlock | undefined {
  return bp.blocks.find((b) => b.id === id);
}

function runOneStep(
  bp: AppBlueprint,
  state: AppState,
  step: TestStep,
  index: number,
): { state: AppState; log: StepLog } {
  const result = (ok: boolean, summary: string) => ({
    state,
    log: { index, kind: step.kind, blockId: step.blockId, ok, summary },
  });
  if (!validStep(step)) return result(false, t("Check the input for this step."));
  const block = findBlock(bp, step.blockId);
  if (!block)
    return result(false, t("Control “{id}” is missing. Choose a different control.", { id: step.blockId }));
  const label = block.label || block.id;
  const wrongControl = () =>
    result(false, t("This step is unavailable for “{label}”. Choose a different control.", { label }));

  switch (step.kind) {
    case "increment":
    case "decrement":
    case "press_key": {
      if (step.kind === "press_key" && step.key === "Enter") {
        if (block.type !== "text_input" || !block.addToListKey) return wrongControl();
        break;
      }
      if (block.type !== "counter") return wrongControl();
      const up = step.kind === "press_key" ? step.key === "ArrowUp" : step.kind === "increment";
      const times = step.kind === "press_key" ? 1 : (step.times ?? 1);
      for (let i = 0; i < times; i++) {
        const action = counterAction(block, state, up ? 1 : -1);
        if (!action)
          return result(
            false,
            t("“{label}” is at its limit ({value}). Try the other direction.", {
              label,
              value: String(state[block.stateKey] ?? 0),
            }),
          );
        state = applyPreviewAction(bp, state, action);
      }
      const control =
        step.kind === "press_key"
          ? up
            ? t("Up arrow")
            : t("Down arrow")
          : up
            ? t("Increase counter")
            : t("Decrease counter");
      return result(
        true,
        t("{action} · {label} is now {value}", {
          action: control,
          label,
          value: String(state[block.stateKey]),
        }),
      );
    }
    case "type":
    case "add_item": {
      if (block.type !== "text_input" || (step.kind === "add_item" && !block.addToListKey))
        return wrongControl();
      const text = step.kind === "type" ? step.text : step.label;
      if (!acceptsText(block, text))
        return result(false, t("Use one line of up to {n} characters.", { n: inputLimit(block) }));
      state = applyPreviewAction(bp, state, { type: "set", key: block.stateKey, value: text });
      if (step.kind === "type")
        return result(true, text ? t("Typed in “{label}”", { label }) : t("Cleared “{label}”", { label }));
      break;
    }
    case "toggle": {
      if (block.type !== "toggle") return wrongControl();
      state = applyPreviewAction(bp, state, { type: "toggle", key: block.stateKey });
      return result(
        true,
        state[block.stateKey] ? t("Turned on “{label}”", { label }) : t("Turned off “{label}”", { label }),
      );
    }
    case "choose": {
      if (block.type !== "choice") return wrongControl();
      const option = block.options.find((o) => o.value === step.value);
      if (!option) return result(false, t("Choose an available option in “{label}”.", { label }));
      // The preview radio group only emits a change when a different option is picked.
      if (selectedOption(block, state) !== option.value)
        state = applyPreviewAction(bp, state, { type: "set", key: block.stateKey, value: option.value });
      return result(true, t("Selected “{option}” in “{label}”", { option: option.label, label }));
    }
    case "toggle_item": {
      if (block.type !== "checklist") return wrongControl();
      const item = visibleItems(block, state)[step.index];
      if (!item)
        return result(
          false,
          t("Item {n} is not visible in “{label}”. Check the filter and row number.", {
            n: step.index + 1,
            label,
          }),
        );
      state = applyPreviewAction(bp, state, { type: "toggle_item", listKey: block.stateKey, id: item.id });
      return result(
        true,
        item.done
          ? t("Unchecked “{item}”", { item: item.label })
          : t("Checked “{item}”", { item: item.label }),
      );
    }
    case "press_action": {
      if (block.type !== "action_button") return wrongControl();
      const action = buttonAction(block);
      if (!action) return wrongControl();
      state = applyPreviewAction(bp, state, action);
      return result(true, t("Pressed “{label}”", { label }));
    }
  }

  // Both Enter and typing followed by a click submit the visible draft.
  const { action, full, invalid, text } = listInput(block, state);
  if (full) return result(false, t("This list has reached its limit of 100 items."));
  if (invalid) return result(false, t("Use one line of up to {n} characters.", { n: inputLimit(block) }));
  if (!action) return result(false, t("Type an item in “{label}” before adding it.", { label }));
  state = applyPreviewAction(bp, state, action);
  return result(
    true,
    step.kind === "press_key"
      ? t("Pressed Enter in {field}", { field: label })
      : t("Added {item}", { item: text.trim() }),
  );
}

// A display fallback (zero or a blank) is not evidence that a calculation worked.
function hasMetricInputs(block: MetricBlock, state: AppState) {
  const value = state[block.stateKey];
  switch (block.aggregation) {
    case "list_total":
    case "list_done":
    case "list_open":
      return Array.isArray(value);
    case "multiply":
    case "quote_total":
      return (
        typeof value === "number" &&
        (block.factorKey ? typeof state[block.factorKey] === "number" : block.aggregation === "multiply") &&
        (!block.rushKey || typeof state[block.rushKey] === "boolean") &&
        (!block.discountKey || typeof state[block.discountKey] === "string")
      );
    default:
      return value !== undefined;
  }
}

export function describeValue(value: string | number | boolean) {
  if (typeof value === "boolean") return value ? t("Yes") : t("No");
  if (typeof value === "string") return value === "" ? t("(Empty)") : `“${value}”`;
  return String(value);
}

export function evaluateAssertion(bp: AppBlueprint, state: AppState, a: TestAssertion): AssertionResult {
  const unavailable = (label: string) => ({
    label,
    expected: a.kind === "state_equals" ? describeValue(a.expected) : String(a.expected),
    actual: t("Unavailable. Check the field and its starting value."),
    passed: false,
  });
  if (a.kind === "metric_equals") {
    const block = findBlock(bp, a.blockId);
    if (block?.type !== "metric" || !hasMetricInputs(block, state))
      return unavailable(block?.label || a.blockId);
    const actual = computeMetricValue(block, state);
    return { label: block.label, expected: a.expected, actual, passed: actual === a.expected };
  }
  const field = bp.blocks.find(
    (b) =>
      b.type !== "metric" && b.type !== "action_button" && b.type !== "note" && b.stateKey === a.stateKey,
  );
  const label = field?.label || a.stateKey;
  const value = state[a.stateKey];
  if (a.kind === "state_equals") {
    if (value === undefined || Array.isArray(value)) return unavailable(label);
    return {
      label,
      expected: describeValue(a.expected),
      actual: describeValue(value),
      passed: value === a.expected,
    };
  }
  if (!Array.isArray(value)) return unavailable(label);
  const total = a.kind === "list_length";
  const count = total ? value.length : value.filter((item) => item.done).length;
  return {
    label: total ? t("Items in {label}", { label }) : t("Completed in {label}", { label }),
    expected: String(a.expected),
    actual: String(count),
    passed: count === a.expected,
  };
}

export function runInteractionCheck(
  bp: AppBlueprint,
  check: InteractionCheck,
  build: CheckRunResult["build"],
  opts?: { maxSteps?: number; maxDurationMs?: number; now?: () => number },
): CheckRunResult {
  const now = opts?.now ?? (() => performance.now());
  const start = now();
  const maxSteps = Math.min(MAX_CHECK_STEPS, opts?.maxSteps ?? MAX_CHECK_STEPS);
  const maxDurationMs = Math.min(MAX_TEST_DURATION_MS, opts?.maxDurationMs ?? MAX_TEST_DURATION_MS);
  let state = createInitialState(bp);
  const steps: StepLog[] = [];
  const assertions: AssertionResult[] = [];
  let limit: CheckRunResult["limit"] =
    check.steps.length > maxSteps || check.assertions.length > MAX_CHECK_STEPS ? "steps" : null;
  for (const step of check.steps.slice(0, maxSteps)) {
    if (now() - start >= maxDurationMs) {
      limit = "time";
      break;
    }
    const res = runOneStep(bp, state, step, steps.length);
    state = res.state;
    steps.push(res.log);
    if (!res.log.ok) break;
  }
  for (const assertion of check.assertions.slice(0, MAX_CHECK_STEPS)) {
    if (now() - start >= maxDurationMs) {
      limit = "time";
      break;
    }
    assertions.push(evaluateAssertion(bp, state, assertion));
  }
  const durationMs = Math.max(0, now() - start);
  if (durationMs >= maxDurationMs) limit = "time";
  const passed =
    !limit && steps.every((s) => s.ok) && assertions.length > 0 && assertions.every((a) => a.passed);
  return {
    checkId: check.id,
    checkName: check.name,
    passed,
    timedOut: !!limit,
    limit,
    durationMs,
    build: { ...build },
    steps,
    assertions,
    finalState: state,
  };
}
