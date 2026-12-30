import type { Engine } from "@/engine";
import { t } from "@/i18n";
import { describe } from "./custom-steps";
import type { AppBlueprint, AppState, InteractionCheck, TestStep } from "./model";
import { projectCall } from "./operations";
import { type CheckRunResult, describeValue, evaluateAssertion } from "./runner";
import type { Source } from "./sharing";

type Stamp = Pick<Source["app"], "id" | "version" | "sha256">;
type Saved = { app: Stamp; metadata: Stamp };
export type TestRequest = { slug: string; source: Saved } & ({ check_id: string } | { steps: TestStep[] });
export type TestReport = {
  slug: string;
  source: Saved | null;
  status: "ready" | "unavailable" | "passed" | "failed" | "steps_completed" | "empty" | "time_limit";
  result: {
    check_id: string | null;
    steps: {
      ok: boolean;
      value?: boolean | number | null;
      error: string | null;
      blockId: string;
      kind: TestStep["kind"];
    }[];
    assertions: { actual: string | boolean | number | null; passed: boolean }[];
    final_state: AppState;
    duration_ms: number;
  } | null;
};

const stamp = ({ id, version, sha256 }: Stamp) => ({ id, version, sha256 });
const matches = (a: Stamp, b: Stamp) => a.id === b.id && a.version === b.version && a.sha256 === b.sha256;

function problem(code: string | null, bp: AppBlueprint, state: AppState, step: TestStep) {
  const b = bp.blocks.find((block) => block.id === step.blockId);
  const label = b?.label || step.blockId;
  if (code === "limit" && b?.type === "counter")
    return t("“{label}” is at its limit ({value}). Try the other direction.", {
      label,
      value: String(state[b.stateKey]),
    });
  if (code === "row" && step.kind === "toggle_item")
    return t("Item {n} is not visible in “{label}”. Check the filter and row number.", {
      n: step.index + 1,
      label,
    });
  if (code === "option") return t("Choose an available option in “{label}”.", { label });
  if (code === "empty") return t("Type an item in “{label}” before adding it.", { label });
  if (code === "full") return t("This list has reached its limit of 100 items.");
  if (code === "text")
    return t("Use one line of up to {n} characters.", {
      n: b?.type === "text_input" && b.addToListKey ? 200 : 2048,
    });
  if (!b) return t("Control “{id}” is missing. Choose a different control.", { id: step.blockId });
  return t("This step is unavailable for “{label}”. Choose a different control.", { label });
}

/** Use the engine's observations. Never infer a pass from an empty or partial response. */
export async function testSaved(
  engine: Engine,
  { app, metadata }: Source,
  bp: AppBlueprint,
  build: CheckRunResult["build"],
  check: InteractionCheck,
  custom = false,
): Promise<CheckRunResult> {
  const source = { app: stamp(app), metadata: stamp(metadata) };
  const report = await projectCall(engine, app.workspace_id, "app_studio.test", {
    slug: build.slug,
    source,
    ...(custom ? { steps: check.steps } : { check_id: check.id }),
  });
  const result = report.result;
  if (
    !result ||
    report.slug !== build.slug ||
    !report.source ||
    !matches(app, report.source.app) ||
    !matches(metadata, report.source.metadata) ||
    result.check_id !== (custom ? null : check.id) ||
    result.steps.some((s, i) => s.kind !== check.steps[i]?.kind || s.blockId !== check.steps[i]?.blockId) ||
    (report.status === "passed" &&
      (!result.assertions.length ||
        result.assertions.length !== check.assertions.length ||
        result.steps.length !== check.steps.length ||
        !result.assertions.every((a) => a.passed) ||
        !result.steps.every((s) => s.ok)))
  )
    throw new Error(t("The saved app changed or could not be verified. Reload it before testing."));
  const timedOut = report.status === "time_limit";
  return {
    checkId: check.id,
    checkName: check.name,
    build,
    passed: report.status === "passed",
    timedOut,
    limit: timedOut ? "time" : null,
    durationMs: result.duration_ms,
    finalState: result.final_state,
    steps: result.steps.map(({ kind, blockId, ok, error, value }, index) => {
      const step = check.steps[index]!;
      return {
        kind,
        blockId,
        index,
        ok,
        summary: ok
          ? describe(step, bp.blocks) + (value == null ? "" : ` · ${describeValue(value)}`)
          : problem(error, bp, result.final_state, step),
      };
    }),
    assertions: result.assertions.map(({ actual, passed }, index) => {
      const assertion = check.assertions[index]!;
      const { label, expected } = evaluateAssertion(bp, result.final_state, assertion);
      return {
        label,
        expected,
        passed,
        actual:
          actual === null
            ? t("Unavailable. Check the field and its starting value.")
            : assertion.kind === "state_equals"
              ? describeValue(actual)
              : String(actual),
      };
    }),
  };
}
