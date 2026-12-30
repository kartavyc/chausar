import { ArrowDown, Check } from "lucide-react";
import type { CodexProgram, OpenCodeProgram, Provider } from "@/contracts";
import { mightFindProgram } from "@/features/ai/installed-programs";
import { nextFor } from "@/features/ai/next";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { isAntigravity, isOpenCode, offersAcpModels, offersZenFree } from "./opencode";
import { offerText } from "./offer";

function installation(p: Provider, remote: boolean, codex?: CodexProgram | null) {
  if (p.id === "codex" && codex && p.state === "not_installed") {
    if (codex.download) return t("Follow the download below. You can cancel it at any time.");
    if (!p.fix?.command && !p.fix?.url) return t("Open Get Codex to review a download or choose a copy.");
    return t("Open Get Codex to review a download or choose a copy. Set up shows manual instructions.");
  }
  return remote
    ? t("Open Set up for instructions. Install {name} on the server, then check again.", { name: p.name })
    : t("Open Set up for instructions. After installing {name}, come back here to check again.", {
        name: p.name,
      });
}

function modelHint(p: Provider) {
  if (offersZenFree(p)) return t("Choose a model under OpenCode Zen without a key. A test may cost money.");
  if (offersAcpModels(p))
    return t("No models marked “without a key” were found. Check again or choose another AI.");
  if (p.connected) return t("No model list yet. Check OpenCode models again or choose another AI.");
  return t("Review what OpenCode can access. Checking the list sends no test message.");
}

/** These are milestones in the existing row, not buttons. Only the engine's
 * current installation, connection and catalogue can advance them. */
export function SetupSteps({
  p,
  remote,
  codex,
  managedOpenCode,
}: {
  p: Provider;
  remote: boolean;
  codex?: CodexProgram | null;
  managedOpenCode?: OpenCodeProgram | null;
}) {
  const missing = mightFindProgram(p);
  const openCode = isOpenCode(p);
  const catalogue = openCode || isAntigravity(p);
  const signIn = !openCode && nextFor(p) === "sign_in";
  const steps = [
    p.state === "unhealthy" && missing ? t("Update app") : t("Install"),
    signIn ? t("Sign in") : catalogue ? t("Models") : t("Connect"),
    t("Test"),
  ];
  const canTest = catalogue ? offersAcpModels(p) : p.connected && !signIn;
  const current = missing ? 0 : canTest ? 2 : 1;
  const hint = missing
    ? openCode && !remote && p.state === "not_installed" && managedOpenCode
      ? managedOpenCode.download
        ? t("Follow the download below. You can cancel it at any time.")
        : managedOpenCode.copies.length && !managedOpenCode.selected
          ? t("OpenCode is downloaded. Choose a copy to use on this Mac.")
          : t("Choose Get OpenCode to review the download.")
      : installation(p, remote, codex)
    : openCode
      ? modelHint(p)
      : isAntigravity(p)
        ? null
        : p.connected && !signIn
          ? t("Check the account and any charges before trying another test.")
          : offerText(p);
  return (
    <div className="mb-1 space-y-2 text-sm text-fg2">
      <ol aria-label={t("Setup steps for {name}", { name: p.name })} className="grid min-w-0 grid-cols-3">
        {steps.map((label, i) => (
          <li
            key={i}
            aria-current={i === current ? "step" : undefined}
            className={cx(
              "relative flex min-w-0 flex-col items-center gap-1 px-1 text-center wrap-anywhere",
              i > 0 &&
                "before:absolute before:top-2.5 before:right-[calc(50%+1rem)] before:h-px before:w-[calc(100%-2rem)] before:bg-line-strong",
              i === current ? "font-semibold text-accent-text" : "text-mute",
            )}
          >
            <span
              aria-hidden
              className={cx(
                "grid size-5 shrink-0 place-items-center rounded-full text-xs font-medium transition-colors duration-200",
                i === current ? "bg-accent text-accent-ink" : "bg-inner",
              )}
            >
              {i < current ? <Check size={14} /> : i + 1}
            </span>
            {label}
          </li>
        ))}
      </ol>
      <div aria-live="polite" aria-atomic="true">
        <span className="sr-only">
          {t("Step {n} of {all}", { n: current + 1, all: steps.length })} · {steps[current]}
        </span>
        {hint && (
          <p className="flex items-start gap-1.5 text-pretty">
            <ArrowDown
              key={current}
              aria-hidden
              size={16}
              className="anim-rise mt-0.5 shrink-0 text-accent-text motion-reduce:animate-none!"
            />
            {hint}
          </p>
        )}
      </div>
      {!catalogue && !p.connected && (
        <p>
          {t(
            "Signing in or connecting can send one test without your chats or files. Your first connection becomes the usual AI across workspaces.",
          )}
        </p>
      )}
    </div>
  );
}
