/** Local interaction checks always start from a fresh copy of one saved version. */
import { Play } from "lucide-react";
import { useState } from "react";
import { EngineError, useEngine, useOp } from "@/engine";
import { language, t, tn } from "@/i18n";
import { Button, Empty, Section, Status } from "@/kit";
import { CustomSteps } from "./custom-steps";
import {
  type AppBlueprint,
  type ProjectMeta,
  type InteractionCheck,
  computeMetricValue,
  projectDir,
} from "./model";
import { type CheckRunResult, checkRuntimeSupport, runInteractionCheck } from "./runner";
import { testSaved } from "./test-report";
import { appChangeError } from "./operations";
import { type Source, sameFile } from "./sharing";

type PanelProps = {
  blueprint: AppBlueprint;
  meta: Pick<ProjectMeta, "runtime" | "runtimeName">;
  build: CheckRunResult["build"];
  onExitHistorical?: () => void;
};

// The editor can deliberately stay pinned to an earlier revision while someone
// else saves. Watch both files here without replacing anyone's draft.
export function SavedTests({
  app,
  metadata,
  reload,
  ...props
}: PanelProps & Source & { reload: () => Promise<void> }) {
  const engine = useEngine();
  const folder = useOp("files.list", { path: projectDir(props.build.slug) });
  const current = useOp("files.get", { path: app.path });
  const project = useOp("files.get", { path: metadata.path });
  const [busy, setBusy] = useState(false);
  const [changed, setChanged] = useState(false);
  const [error, setError] = useState<ReturnType<typeof appChangeError> | null>(null);
  const matches = (a: typeof current, m: typeof project) =>
    !!a.data &&
    !!m.data &&
    !a.error &&
    !m.error &&
    sameFile(a.data, app) &&
    sameFile(m.data, metadata) &&
    a.data.path === app.path &&
    m.data.path === metadata.path;
  if (props.meta.runtime !== "declarative") return <TestsPanel {...props} />;
  if (current.isLoading || project.isLoading || folder.isLoading)
    return (
      <p role="status" className="p-4">
        {t("Checking the saved version…")}
      </p>
    );
  if (
    error ||
    changed ||
    !matches(current, project) ||
    folder.error ||
    folder.data?.some((f) => f.kind === "file" && f.name === "project.godot")
  )
    return (
      <div className="space-y-2 p-4">
        <p role="status">
          {error
            ? [error.message, error.recovery].join(" ")
            : t("The saved app changed or could not be verified. Reload it before testing.")}
        </p>
        <Button
          busy={busy}
          onClick={async () => {
            setBusy(true);
            try {
              await Promise.all([current.refetch(), project.refetch(), folder.refetch(), reload()]);
              setChanged(false);
              setError(null);
            } catch {
              setChanged(true);
            } finally {
              setBusy(false);
            }
          }}
        >
          {t("Reload latest")}
        </Button>
      </div>
    );
  const verify: Verify = async (checks, apply, custom) => {
    if (busy) return;
    setBusy(true);
    try {
      const results: CheckRunResult[] = [];
      for (const check of checks) {
        results.push(
          props.onExitHistorical
            ? runInteractionCheck(props.blueprint, check, props.build)
            : await testSaved(engine, { app, metadata }, props.blueprint, props.build, check, custom),
        );
      }
      // An edit while running a batch also retires checks that finished earlier.
      const [a, m, dir] = await Promise.all([current.refetch(), project.refetch(), folder.refetch()]);
      if (
        matches(a, m) &&
        dir.data &&
        !dir.error &&
        !dir.data.some((f) => f.kind === "file" && f.name === "project.godot")
      )
        apply(results);
      else setChanged(true);
    } catch (e) {
      if (e instanceof EngineError && e.code !== "conflict") setError(appChangeError(e));
      else setChanged(true);
    } finally {
      setBusy(false);
    }
  };
  return <TestsPanel {...props} busy={busy} verify={verify} />;
}

type Verify = (
  checks: InteractionCheck[],
  apply: (results: CheckRunResult[]) => void,
  custom?: boolean,
) => void;
type RunProps = PanelProps & { busy?: boolean; verify?: Verify };
export function TestsPanel(props: RunProps) {
  const support = checkRuntimeSupport(props.meta);
  if (!support.supported)
    return (
      <div className="p-4">
        <div className="wrap-anywhere rounded-lg border border-line bg-surface p-4" role="status">
          <Status tone="needs">{t("Testing not supported here")}</Status>
          <p className="mt-2 font-medium">{support.reason}</p>
          <p className="mt-1 text-sm text-fg2">{support.recovery}</p>
        </div>
      </div>
    );
  const { slug, version, sha256 } = props.build;
  return (
    <LocalChecks
      key={JSON.stringify([slug, version, sha256, !!props.onExitHistorical, language()])}
      {...props}
    />
  );
}

function LocalChecks({ blueprint, build, onExitHistorical, busy, verify }: RunProps) {
  const run: Verify =
    verify ?? ((checks, apply) => apply(checks.map((check) => runInteractionCheck(blueprint, check, build))));
  const [results, setResults] = useState<Record<string, CheckRunResult>>({});
  const [customResult, setCustomResult] = useState<CheckRunResult | null>(null);
  const runAll = () =>
    run(blueprint.checks, (completed) =>
      setResults(Object.fromEntries(completed.map((r) => [r.checkId, r]))),
    );
  return (
    <fieldset disabled={busy} aria-busy={busy} className="flex min-w-0 flex-col gap-6 wrap-anywhere p-4">
      <legend className="sr-only">{t("Tests")}</legend>
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-inner px-3 py-2 text-sm text-fg2">
        <span className="font-medium">
          {onExitHistorical
            ? t("Testing a version from history ({n})", { n: build.version })
            : t("Testing build version {n}", { n: build.version })}
          {build.sha256 && ` · ${build.sha256.slice(0, 10)}`}
        </span>
        {onExitHistorical && (
          <Button size="sm" onClick={onExitHistorical}>
            {t("Back to current")}
          </Button>
        )}
        <span>
          {t("Each check starts with the saved values. It leaves your preview and files unchanged.")}
        </span>
      </div>
      <Section title={t("Saved interaction checks")} className="mb-0">
        {blueprint.checks.length === 0 ? (
          <Empty title={t("No saved checks in this app")}>
            {t("Run a custom step sequence below to verify your controls locally.")}
          </Empty>
        ) : (
          <div className="flex flex-col gap-3">
            <Button className="self-start" size="sm" icon={Play} onClick={runAll}>
              {t("Run all checks")}
            </Button>
            {blueprint.checks.map((check) => {
              const res = results[check.id];
              return (
                <div
                  key={check.id}
                  role="group"
                  aria-label={check.name}
                  className="flex flex-col gap-2 rounded-md border border-line bg-surface p-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0">
                      <p className="font-medium">{check.name}</p>
                      <p className="text-xs text-fg2">
                        {tn(check.steps.length, "1 step", "{n} steps")} ·{" "}
                        {tn(check.assertions.length, "1 expected result", "{n} expected results")}
                      </p>
                    </div>
                    <Button
                      size="sm"
                      icon={Play}
                      aria-label={t("Run check · {name}", { name: check.name })}
                      onClick={() =>
                        run([check], ([result]) => {
                          if (result) setResults((prev) => ({ ...prev, [check.id]: result }));
                        })
                      }
                    >
                      {t("Run check")}
                    </Button>
                  </div>
                  <div aria-live="polite">
                    {res && !busy && (
                      <ResultSummary result={res} blueprint={blueprint} historical={!!onExitHistorical} />
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </Section>
      <Section title={t("Custom local steps")} className="mb-0">
        <div className="flex flex-col gap-3 rounded-md border border-line bg-surface p-3">
          <CustomSteps
            blueprint={blueprint}
            onEdit={() => setCustomResult(null)}
            onRun={(steps) =>
              run(
                [{ id: "custom_run", name: t("Custom interaction sequence"), steps, assertions: [] }],
                ([result]) => setCustomResult(result ?? null),
                true,
              )
            }
          />
          <div aria-live="polite">
            {customResult && !busy && (
              <ResultSummary result={customResult} blueprint={blueprint} historical={!!onExitHistorical} />
            )}
          </div>
        </div>
      </Section>
    </fieldset>
  );
}

function ResultSummary({
  result,
  blueprint,
  historical,
}: {
  result: CheckRunResult;
  blueprint: AppBlueprint;
  historical: boolean;
}) {
  const tried = !result.limit && !result.assertions.length && result.steps.every((s) => s.ok);
  const status = result.passed
    ? t("Passed")
    : result.limit === "time"
      ? t("Time limit reached")
      : result.limit === "steps"
        ? t("Reached step limit")
        : tried
          ? result.steps.length
            ? t("Steps completed")
            : t("Nothing to check")
          : t("Failed");
  return (
    <div className="flex flex-col gap-2 rounded-md border border-line bg-bg p-2.5 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Status tone={result.passed ? "done" : tried ? "quiet" : "trouble"}>{status}</Status>
        <span className="text-xs text-fg2">
          {historical
            ? t("Version {n} from history", { n: result.build.version })
            : t("Version {n}", { n: result.build.version })}
        </span>
      </div>
      {result.limit && <p>{t("Try fewer steps and run again.")}</p>}
      {tried && <p>{t("No expected result was set. Review what happened below.")}</p>}
      {result.steps.length > 0 && (
        <ol className="list-decimal space-y-1 pl-5">
          {result.steps.map((s) => (
            <li key={s.index} className={s.ok ? "text-fg2" : "text-fail"}>
              {s.summary}
            </li>
          ))}
        </ol>
      )}
      {result.assertions.length > 0 && (
        <ul className="space-y-1 border-t border-line pt-2">
          {result.assertions.map((a, i) => (
            <li key={i} className={a.passed ? "text-fg" : "text-fail"}>
              {a.label} · {a.actual} {!a.passed && t("(expected {value})", { value: a.expected })}
            </li>
          ))}
        </ul>
      )}
      {tried &&
        blueprint.blocks.map(
          (b) =>
            b.type === "metric" && (
              <p key={b.id}>
                {b.label} · {computeMetricValue(b, result.finalState)}
              </p>
            ),
        )}
    </div>
  );
}
