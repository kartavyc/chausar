/**
 * Local bounded interaction test panel for App Studio.
 * Runs time- and step-limited pointer/keyboard checks against a specific build version and hash,
 * and reports unsupported external runtimes clearly without faking results.
 */
import { Play, Plus } from "lucide-react";
import { useState } from "react";
import { t, tn } from "@/i18n";
import { Button, Empty, Field, Input, Section, Select, Status, Tag } from "@/kit";
import {
  type AppBlueprint,
  type InteractionCheck,
  type ProjectMeta,
  type TestStep,
  MAX_CHECK_STEPS,
} from "./model";
import { type CheckRunResult, checkRuntimeSupport, runInteractionCheck } from "./runner";

type QuickStepKind = "increment" | "decrement" | "toggle" | "press_action" | "add_item";

export function TestsPanel({
  blueprint,
  meta,
  build,
}: {
  blueprint: AppBlueprint;
  meta: Pick<ProjectMeta, "runtime" | "runtimeName">;
  build: { slug: string; version: number; sha256: string };
}) {
  const support = checkRuntimeSupport(meta);
  const [results, setResults] = useState<Record<string, CheckRunResult>>({});
  const [customResult, setCustomResult] = useState<CheckRunResult | null>(null);
  const [stepKind, setStepKind] = useState<QuickStepKind>("increment");
  const [targetBlock, setTargetBlock] = useState<string>(() => blueprint.blocks[0]?.id ?? "");
  const [stepText, setStepText] = useState("");
  const [customSteps, setCustomSteps] = useState<TestStep[]>([]);

  if (!support.supported) {
    return (
      <div className="flex flex-col gap-3 p-4">
        <div className="rounded-lg border border-line bg-surface p-4" role="status">
          <div className="mb-2 flex items-center gap-2">
            <Status tone="needs">{t("Testing not supported here")}</Status>
            <Tag>{support.runtime}</Tag>
          </div>
          <p className="font-medium">
            {t("Cannot run simulated input tests for {runtime} on this computer.", {
              runtime: support.runtime,
            })}
          </p>
          <p className="mt-1 text-sm text-fg2">
            {t("Install or open {runtime} directly to test this project, or use a declarative mini app.", {
              runtime: support.runtime,
            })}
          </p>
        </div>
      </div>
    );
  }

  const runCheck = (check: InteractionCheck) => {
    const res = runInteractionCheck(blueprint, check, build);
    setResults((prev) => ({ ...prev, [check.id]: res }));
  };

  const runAll = () => {
    const next: Record<string, CheckRunResult> = {};
    for (const c of blueprint.checks) {
      next[c.id] = runInteractionCheck(blueprint, c, build);
    }
    setResults(next);
  };

  const interactiveBlocks = blueprint.blocks.filter((b) => {
    switch (stepKind) {
      case "increment":
      case "decrement":
        return b.type === "counter";
      case "toggle":
        return b.type === "toggle";
      case "press_action":
        return b.type === "action_button";
      case "add_item":
        return b.type === "text_input" && !!b.addToListKey;
    }
  });
  const effectiveTarget = interactiveBlocks.some((b) => b.id === targetBlock)
    ? targetBlock
    : (interactiveBlocks[0]?.id ?? "");

  const addCustomStep = () => {
    if (!effectiveTarget || customSteps.length >= MAX_CHECK_STEPS) return;
    setCustomResult(null);
    let step: TestStep;
    if (stepKind === "add_item") {
      step = { kind: "add_item", blockId: effectiveTarget, label: stepText.trim() || t("Sample item") };
    } else {
      step = { kind: stepKind, blockId: effectiveTarget };
    }
    setCustomSteps((prev) => [...prev, step]);
    setStepText("");
  };

  const runCustom = () => {
    if (customSteps.length === 0) return;
    const check: InteractionCheck = {
      id: "custom_run",
      name: t("Custom interaction sequence"),
      steps: customSteps,
      assertions: [],
    };
    setCustomResult(runInteractionCheck(blueprint, check, build));
  };

  return (
    <div className="flex flex-col gap-6 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-inner px-3 py-2 text-xs text-fg2">
        <span>
          {t("Testing build version {n}", { n: build.version })}
          {build.sha256 ? ` · ${build.sha256.slice(0, 10)}` : ""}
        </span>
        <span>{t("Bounded local simulation, no external actions")}</span>
      </div>

      <Section
        title={t("Saved interaction checks")}
        className="mb-0"
        aside={
          blueprint.checks.length > 0 && (
            <Button size="sm" icon={Play} onClick={runAll}>
              {t("Run all checks")}
            </Button>
          )
        }
      >
        {blueprint.checks.length === 0 ? (
          <Empty title={t("No saved checks in this app")}>
            {t("Run a custom step sequence below to verify your controls locally.")}
          </Empty>
        ) : (
          <div className="flex flex-col gap-3">
            {blueprint.checks.map((check) => {
              const res = results[check.id];
              const isStale =
                res && (res.build.version !== build.version || res.build.sha256 !== build.sha256);
              return (
                <div
                  key={check.id}
                  className="flex flex-col gap-2 rounded-md border border-line bg-surface p-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0">
                      <p className="font-medium">{check.name}</p>
                      <p className="text-xs text-fg2">
                        {tn(check.steps.length, "1 step", "{n} steps")} ·{" "}
                        {tn(check.assertions.length, "1 assertion", "{n} assertions")}
                      </p>
                    </div>
                    <Button size="sm" icon={Play} onClick={() => runCheck(check)}>
                      {t("Run check")}
                    </Button>
                  </div>
                  {res && <ResultSummary result={res} stale={Boolean(isStale)} />}
                </div>
              );
            })}
          </div>
        )}
      </Section>

      <Section title={t("Custom local steps")} className="mb-0">
        <div className="flex flex-col gap-3 rounded-md border border-line bg-surface p-3">
          <div className="grid grid-cols-2 gap-2 narrow:grid-cols-1">
            <Field label={t("Step action")}>
              <Select
                value={stepKind}
                onChange={setStepKind}
                options={[
                  { value: "increment", label: t("Increase counter") },
                  { value: "decrement", label: t("Decrease counter") },
                  { value: "toggle", label: t("Toggle switch") },
                  { value: "add_item", label: t("Add list item") },
                  { value: "press_action", label: t("Press action button") },
                ]}
              />
            </Field>
            {effectiveTarget ? (
              <Field label={t("Target control")}>
                <Select
                  value={effectiveTarget}
                  onChange={setTargetBlock}
                  options={interactiveBlocks.map((b) => ({
                    value: b.id,
                    label: "label" in b && b.label ? `${b.label} (${b.id})` : b.id,
                  }))}
                />
              </Field>
            ) : (
              <p className="self-center text-sm text-fg2" role="status">
                {t("This app has no matching control. Choose another step.")}
              </p>
            )}
          </div>

          {stepKind === "add_item" && (
            <Field label={t("Item text")}>
              <Input
                value={stepText}
                maxLength={200}
                placeholder={t("Sample item")}
                onChange={(e) => setStepText(e.target.value)}
              />
            </Field>
          )}

          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              icon={Plus}
              disabled={!effectiveTarget}
              why={customSteps.length >= MAX_CHECK_STEPS ? t("Reached step limit") : null}
              onClick={addCustomStep}
            >
              {t("Add step")}
            </Button>
            <Button size="sm" icon={Play} disabled={customSteps.length === 0} onClick={runCustom}>
              {t("Run sequence")}
            </Button>
            {customSteps.length > 0 && (
              <Button
                size="sm"
                kind="ghost"
                onClick={() => {
                  setCustomSteps([]);
                  setCustomResult(null);
                }}
              >
                {t("Clear steps")}
              </Button>
            )}
          </div>

          {customSteps.length > 0 && (
            <ol className="list-decimal space-y-1 pl-5 text-sm text-fg2">
              {customSteps.map((s, i) => (
                <li key={i}>
                  {s.kind} · <span className="font-mono text-xs">{s.blockId}</span>
                </li>
              ))}
            </ol>
          )}

          {customResult && (
            <ResultSummary
              result={customResult}
              stale={
                customResult.build.version !== build.version || customResult.build.sha256 !== build.sha256
              }
            />
          )}
        </div>
      </Section>
    </div>
  );
}

function ResultSummary({ result, stale }: { result: CheckRunResult; stale: boolean }) {
  return (
    <div className="flex flex-col gap-2 rounded-md border border-line bg-bg p-2.5 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Status tone={result.passed ? "done" : "trouble"}>
          {result.passed ? t("Passed") : result.timedOut ? t("Reached step limit") : t("Failed")}
        </Status>
        <div className="flex items-center gap-2 text-xs text-fg2">
          <span>{t("Version {n}", { n: result.build.version })}</span>
          {stale && <Tag>{t("Older build")}</Tag>}
        </div>
      </div>

      {result.steps.length > 0 && (
        <ul className="space-y-1 text-xs">
          {result.steps.map((s) => (
            <li key={s.index} className={s.ok ? "text-fg2" : "text-fail"}>
              {s.index + 1}. {s.summary}
            </li>
          ))}
        </ul>
      )}

      {result.assertions.length > 0 && (
        <ul className="space-y-1 border-t border-line pt-2 text-xs">
          {result.assertions.map((a, i) => (
            <li key={i} className={a.passed ? "text-fg" : "text-fail"}>
              {a.label}: {a.actual} {a.passed ? "" : `(${t("expected {value}", { value: a.expected })})`}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
