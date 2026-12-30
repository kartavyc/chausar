import { useState } from "react";
import type { HermesEnvironment, ScannedAcpAgent } from "@/contracts";
import { asError, type EngineError, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { WindowReading } from "@/features/ai/plan-ring";
import { accountCheck } from "@/features/ai/plan-window";
import { t } from "@/i18n";
import { Button, ErrorNote, Section, useNow } from "@/kit";

/** The first render is local. Each check contacts just the account the owner picked. */
export function AiProgramChecks() {
  const canRead = useHas("providers.plan_usage");
  const canRefresh = useHas("providers.refresh_plan_usage");
  const canScan = useHas("providers.scan_acp_agents");
  const canInspect = useHas("providers.hermes_environment");
  const usage = useOp("providers.plan_usage", {}, { enabled: canRead, topics: ["providers"] });
  const call = useCall();
  const { timezone } = useWorkspace();
  const now = useNow(true);
  const [programs, setPrograms] = useState<ScannedAcpAgent[]>();
  const [hermes, setHermes] = useState<HermesEnvironment>();
  const [error, fail] = useState<EngineError>();
  const [busy, start] = useState<string>();

  async function check(id: string, run: () => Promise<void>) {
    if (busy) return;
    fail(undefined);
    start(id);
    try {
      await run();
    } catch (e) {
      fail(asError(e));
    } finally {
      start(undefined);
    }
  }

  return (
    <>
      {canRead && !!usage.data?.length && (
        <Section title={t("Connected plan limits")}>
          <div className="divide-y divide-line text-sm">
            {usage.data.map((account) => (
              <div
                role="group"
                aria-label={account.provider_name}
                className="grid gap-2 py-3"
                key={account.provider_id}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <strong>{account.provider_name}</strong>
                  {canRefresh && (
                    <Button
                      disabled={!!busy}
                      busy={busy === account.provider_id}
                      onClick={() =>
                        void check(account.provider_id, async () => {
                          await call("providers.refresh_plan_usage", { id: account.provider_id });
                          await usage.refetch();
                        })
                      }
                    >
                      {t("Check {name} limits", { name: account.provider_name })}
                    </Button>
                  )}
                </div>
                {account.limits.length ? (
                  account.limits.map((limit, index) => (
                    <WindowReading
                      key={index}
                      limit={limit}
                      recent={accountCheck(account.checked_at, now).recent}
                      now={now}
                      timezone={timezone}
                    />
                  ))
                ) : (
                  <p className="text-fg2">{t("No plan limit readings recorded yet.")}</p>
                )}
              </div>
            ))}
          </div>
        </Section>
      )}
      {canRead && usage.error && <ErrorNote error={usage.error} />}
      {error && <ErrorNote error={error} />}
      {(canScan || canInspect) && (
        <Section title={t("Installed AI programs")}>
          <div className="grid gap-3 text-sm">
            <p className="text-fg2">
              {t("Check for programs on this computer without starting them or signing in.")}
            </p>
            <div className="flex flex-wrap gap-2">
              {canScan && (
                <Button
                  disabled={!!busy}
                  busy={busy === "scan"}
                  onClick={() =>
                    void check("scan", async () => setPrograms(await call("providers.scan_acp_agents", {})))
                  }
                >
                  {t("Scan programs")}
                </Button>
              )}
              {canInspect && (
                <Button
                  disabled={!!busy}
                  busy={busy === "inspect"}
                  onClick={() =>
                    void check("inspect", async () =>
                      setHermes(await call("providers.hermes_environment", {})),
                    )
                  }
                >
                  {t("Inspect Hermes")}
                </Button>
              )}
            </div>
            {programs && (
              <ul className="grid gap-1">
                {programs.map((p) => (
                  <li key={p.id} className="flex justify-between gap-3">
                    <span>{p.name}</span>
                    <span className="text-fg2">{p.found ? t("Program found") : t("Program not found")}</span>
                  </li>
                ))}
              </ul>
            )}
            {hermes && (
              <p role="status">
                {hermes.exists
                  ? t("Hermes has {memories} memory files and {skills} skill folders.", {
                      memories: hermes.memory_files,
                      skills: hermes.skills.length,
                    })
                  : t("No Hermes folder was found.")}
              </p>
            )}
          </div>
        </Section>
      )}
    </>
  );
}
