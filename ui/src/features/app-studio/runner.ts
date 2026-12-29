/**
 * Bounded, deterministic local interaction tester for declarative App Studio previews.
 * Ties every observation to a specific project slug, file version and content hash.
 * Reports unsupported external runtimes (such as Godot) cleanly without faking results.
 */
import { t } from "@/i18n";
import {
  type AppBlock,
  type AppBlueprint,
  type AppState,
  type ChecklistItem,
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
  if (meta.runtime === "godot") {
    return {
      supported: false,
      runtime: meta.runtimeName || "Godot",
      reason: "This computer does not have a Godot runtime connected for local App Studio testing.",
      recovery:
        "Open the project in Godot on this computer, or use a declarative mini app for in-app testing.",
    };
  }
  return {
    supported: false,
    runtime: meta.runtimeName || "External runtime",
    reason: "This project uses an external runtime that App Studio cannot run locally.",
    recovery: "Edit or test it with its own tool, or switch to a declarative mini app.",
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
  const block = findBlock(bp, step.blockId);
  if (!block) {
    return {
      state,
      log: {
        index,
        kind: step.kind,
        blockId: step.blockId,
        ok: false,
        summary: `Control "${step.blockId}" was not found in this build.`,
      },
    };
  }

  switch (step.kind) {
    case "increment":
    case "decrement": {
      if (block.type !== "counter") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not a counter.`,
          },
        };
      }
      const times = Math.max(1, Math.min(20, Math.floor(step.times ?? 1)));
      const dir = step.kind === "increment" ? 1 : -1;
      let next = state;
      for (let i = 0; i < times; i++) {
        next = applyPreviewAction(bp, next, {
          type: "increment",
          key: block.stateKey,
          delta: (block.step ?? 1) * dir,
          min: block.min,
          max: block.max,
        });
      }
      return {
        state: next,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: true,
          summary: `${block.label} -> ${String(next[block.stateKey])}`,
        },
      };
    }
    case "type": {
      if (block.type !== "text_input") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not a text field.`,
          },
        };
      }
      const next = applyPreviewAction(bp, state, { type: "set", key: block.stateKey, value: step.text });
      return {
        state: next,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: true,
          summary: `Typed into ${block.label}`,
        },
      };
    }
    case "toggle": {
      if (block.type !== "toggle") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not a toggle.`,
          },
        };
      }
      const next = applyPreviewAction(bp, state, { type: "toggle", key: block.stateKey });
      return {
        state: next,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: true,
          summary: `${block.label} -> ${next[block.stateKey] ? "on" : "off"}`,
        },
      };
    }
    case "choose": {
      if (block.type !== "choice") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not a choice control.`,
          },
        };
      }
      if (!block.options.some((o) => o.value === step.value)) {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `Option "${step.value}" is not available in ${block.label}.`,
          },
        };
      }
      const next = applyPreviewAction(bp, state, { type: "set", key: block.stateKey, value: step.value });
      return {
        state: next,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: true,
          summary: `${block.label} -> ${step.value}`,
        },
      };
    }
    case "add_item": {
      if (block.type !== "text_input" || !block.addToListKey) {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" cannot add items to a list.`,
          },
        };
      }
      const next = applyPreviewAction(bp, state, {
        type: "add_item",
        listKey: block.addToListKey,
        label: step.label,
        clearTextKey: block.stateKey,
      });
      return {
        state: next,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: next !== state,
          summary:
            next === state
              ? t("Nothing was added. Check the item text and list limit.")
              : t("Added {item}", { item: step.label }),
        },
      };
    }
    case "toggle_item": {
      if (block.type !== "checklist") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not a checklist.`,
          },
        };
      }
      const list = Array.isArray(state[block.stateKey]) ? (state[block.stateKey] as ChecklistItem[]) : [];
      const filter = block.filterKey && state[block.filterKey];
      const item = list.filter((row) =>
        filter === "open" ? !row.done : filter === "done" ? row.done : true,
      )[step.index];
      if (!item) {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `Item ${step.index + 1} was not found in ${block.label}.`,
          },
        };
      }
      const next = applyPreviewAction(bp, state, {
        type: "toggle_item",
        listKey: block.stateKey,
        id: item.id,
      });
      return {
        state: next,
        log: { index, kind: step.kind, blockId: step.blockId, ok: true, summary: `Toggled "${item.label}"` },
      };
    }
    case "press_action": {
      if (block.type !== "action_button") {
        return {
          state,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: false,
            summary: `"${block.label}" is not an action button.`,
          },
        };
      }
      let next = state;
      if (block.action === "reset_state") {
        next = applyPreviewAction(bp, state, { type: "reset" });
      } else if (block.action === "clear_done" && block.stateKey) {
        next = applyPreviewAction(bp, state, { type: "clear_done", listKey: block.stateKey });
      } else if (block.action === "set_state" && block.stateKey && block.value !== undefined) {
        next = applyPreviewAction(bp, state, { type: "set", key: block.stateKey, value: block.value });
      } else if (block.action === "increment" && block.stateKey) {
        next = applyPreviewAction(bp, state, {
          type: "increment",
          key: block.stateKey,
          delta: block.delta ?? 1,
        });
      }
      return {
        state: next,
        log: { index, kind: step.kind, blockId: step.blockId, ok: true, summary: `Pressed "${block.label}"` },
      };
    }
    case "press_key": {
      if (block.type === "text_input" && step.key === "Enter" && block.addToListKey) {
        const draft = typeof state[block.stateKey] === "string" ? (state[block.stateKey] as string) : "";
        const next = applyPreviewAction(bp, state, {
          type: "add_item",
          listKey: block.addToListKey,
          label: draft,
          clearTextKey: block.stateKey,
        });
        return {
          state: next,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: next !== state,
            summary:
              next === state
                ? t("Nothing was added. Check the item text and list limit.")
                : t("Pressed Enter in {field}", { field: block.label }),
          },
        };
      }
      if (block.type === "counter" && (step.key === "ArrowUp" || step.key === "ArrowDown")) {
        const dir = step.key === "ArrowUp" ? 1 : -1;
        const next = applyPreviewAction(bp, state, {
          type: "increment",
          key: block.stateKey,
          delta: (block.step ?? 1) * dir,
          min: block.min,
          max: block.max,
        });
        return {
          state: next,
          log: {
            index,
            kind: step.kind,
            blockId: step.blockId,
            ok: true,
            summary: `Pressed ${step.key} on ${block.label} -> ${String(next[block.stateKey])}`,
          },
        };
      }
      return {
        state,
        log: {
          index,
          kind: step.kind,
          blockId: step.blockId,
          ok: false,
          summary: `Key "${step.key}" has no action on ${block.label}.`,
        },
      };
    }
  }
}

function evaluateAssertion(bp: AppBlueprint, state: AppState, a: TestAssertion): AssertionResult {
  switch (a.kind) {
    case "state_equals": {
      const actual = state[a.stateKey];
      return {
        label: `State ${a.stateKey}`,
        expected: String(a.expected),
        actual: actual === undefined ? "unset" : String(actual),
        passed: actual === a.expected,
      };
    }
    case "list_length": {
      const list = Array.isArray(state[a.stateKey]) ? (state[a.stateKey] as ChecklistItem[]) : [];
      return {
        label: `Items in ${a.stateKey}`,
        expected: String(a.expected),
        actual: String(list.length),
        passed: list.length === a.expected,
      };
    }
    case "list_done_count": {
      const list = Array.isArray(state[a.stateKey]) ? (state[a.stateKey] as ChecklistItem[]) : [];
      const done = list.filter((i) => i.done).length;
      return {
        label: `Done in ${a.stateKey}`,
        expected: String(a.expected),
        actual: String(done),
        passed: done === a.expected,
      };
    }
    case "metric_equals": {
      const block = findBlock(bp, a.blockId);
      const actual = block && block.type === "metric" ? computeMetricValue(block, state) : "missing";
      return {
        label: block && block.type === "metric" ? block.label : a.blockId,
        expected: a.expected,
        actual,
        passed: actual === a.expected,
      };
    }
  }
}

export function runInteractionCheck(
  bp: AppBlueprint,
  check: InteractionCheck,
  build: { slug: string; version: number; sha256: string },
  opts?: { maxSteps?: number; maxDurationMs?: number; now?: () => number },
): CheckRunResult {
  const now = opts?.now ?? (() => Date.now());
  const start = now();
  const maxSteps = Math.min(MAX_CHECK_STEPS, opts?.maxSteps ?? MAX_CHECK_STEPS);
  const maxDurationMs = Math.min(MAX_TEST_DURATION_MS, opts?.maxDurationMs ?? MAX_TEST_DURATION_MS);

  let state = createInitialState(bp);
  const steps: StepLog[] = [];
  let timedOut = false;

  const bounded = check.steps.slice(0, maxSteps);
  for (let i = 0; i < bounded.length; i++) {
    if (now() - start > maxDurationMs) {
      timedOut = true;
      break;
    }
    const res = runOneStep(bp, state, bounded[i]!, i);
    state = res.state;
    steps.push(res.log);
  }
  if (check.steps.length > maxSteps) {
    timedOut = true;
  }

  const assertions = check.assertions.map((a) => evaluateAssertion(bp, state, a));
  const passed = !timedOut && steps.every((s) => s.ok) && assertions.every((a) => a.passed);

  return {
    checkId: check.id,
    checkName: check.name,
    passed,
    timedOut,
    durationMs: Math.max(0, now() - start),
    build,
    steps,
    assertions,
    finalState: state,
  };
}
