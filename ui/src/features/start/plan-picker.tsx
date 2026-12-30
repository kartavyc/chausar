import { ArrowLeft, ChevronRight, RefreshCw } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import type { CodexProgram } from "@/contracts";
import { type Provider, useAction, useHas } from "@/engine";
import { mightFindProgram } from "@/features/ai/installed-programs";
import { useMay } from "@/shell/role";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { isAntigravity, isOpenCode } from "./opencode";

export function planName(p: Provider) {
  if (p.custom || p.kind !== "program") return;
  if (p.id === "codex") return t("ChatGPT with Codex");
  if (p.id === "claude") return t("Claude with Claude Code");
  if (isAntigravity(p)) return t("Google AI with Antigravity");
}

/** Only remember which page to show. A restored choice never opens a dialog,
 * accepts a warning, starts a download or signs anyone in. */
export function usePlanPicker(
  key: string | undefined,
  list: Provider[],
  resume: boolean,
  openCode: Provider | undefined,
  managed?: CodexProgram | null,
  localDesktop = false,
) {
  const title = useRef<HTMLHeadingElement>(null);
  const moved = useRef(false);
  const storage = key && key + ".plan";
  const [choice, set] = useState(() => {
    try {
      if (!storage) return null;
      // A new desktop window has no session storage after quitting the app.
      // Remember only the built-in plan page for this local workspace.
      return sessionStorage.getItem(storage) ?? (localDesktop ? localStorage.getItem(storage) : null);
    } catch {
      return null;
    }
  });
  // A reviewed model list or an unfinished sign-in is already a connection.
  // Resume that same path, but never displace another saved account.
  const [showPlans] = useState(() => {
    if (!key) return false;
    if (!resume) return true;
    const saved = list.filter((p) => p.connected || p.default);
    return saved.length === 1 && saved[0]?.id === choice && !saved[0]?.custom;
  });
  useLayoutEffect(() => {
    if (moved.current) title.current?.focus();
    moved.current = false;
  }, [choice]);
  const plans = showPlans
    ? list.filter(
        (p) =>
          planName(p) &&
          (p.state !== "not_installed" || p.fix?.kind === "install" || (p.id === "codex" && managed)),
      )
    : [];
  const selected = plans.find((p) => p.id === choice);
  const checkingModels = showPlans && choice === "opencode" && !!openCode;
  const without = (showPlans && choice === "without") || checkingModels;
  const choose = (id?: string) => {
    moved.current = true;
    set(id ?? null);
    if (!storage) return;
    try {
      const page = id === "without" || id === "opencode" || plans.some((p) => p.id === id) ? id : undefined;
      for (const target of localDesktop ? [sessionStorage, localStorage] : [sessionStorage]) {
        if (page) target.setItem(storage, page);
        else target.removeItem(storage);
      }
    } catch {
      // Browsers can block storage. Back still works in this window.
    }
  };
  return { enabled: plans.length > 0, plans, selected, without, checkingModels, choose, title, managed };
}

function planHint(p: Provider, managed?: CodexProgram | null) {
  if (p.id === "codex" && p.state === "not_installed" && managed) {
    if (managed.copies.length) return t("Choose a downloaded copy of Codex");
    return managed.system_found ? t("Review the connection") : t("Download Codex first");
  }
  if (p.state === "not_installed") return t("Install {name} first", { name: p.name });
  if (p.fix?.kind === "install") return t("Update {name} first", { name: p.name });
  if (p.state === "needs_sign_in") return t("App found. Sign in to continue.");
  if (p.connected) return t("Saved connection");
  if (p.state === "off") return t("App found. Check your connection next.");
  return t("Review the connection");
}

export function PlanPicker({
  picker,
  back,
  busy,
  local,
  openCode,
  hasKey,
  featured,
}: {
  picker: ReturnType<typeof usePlanPicker>;
  back: () => void;
  busy: boolean;
  local: boolean;
  openCode?: Provider;
  hasKey: boolean;
  featured: boolean;
}) {
  const { selected, without, plans, choose, title, managed } = picker;
  const group = useId();
  const available = plans.filter((p) => !mightFindProgram(p));
  const install = plans.filter(mightFindProgram);
  const noPlan = {
    id: openCode ? "opencode" : "without",
    name: t("No AI plan"),
    hint: openCode
      ? mightFindProgram(openCode)
        ? t("Set up OpenCode to look for models that don’t need a key.")
        : t("Check OpenCode for models that don’t need a key.")
      : local
        ? t("Look for AI on this computer without signing in.")
        : hasKey
          ? t("Use a separately billed key or explore first.")
          : t("Try an example without signing in."),
  };
  const option = (p: Provider) => ({ id: p.id, name: planName(p), hint: planHint(p, managed) });
  const items = [
    ...(openCode || local ? [noPlan] : []),
    ...available.map(option),
    ...(!openCode && !local ? [noPlan] : []),
    ...install.map(option),
  ];
  return (
    <div className="min-w-0 space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2
          ref={title}
          tabIndex={-1}
          className="scroll-mt-4 rounded-sm font-semibold focus-visible:outline-2! focus-visible:outline-offset-4 focus-visible:outline-focus"
        >
          {selected ? planName(selected) : without ? t("Without an AI plan") : t("Do you have an AI plan?")}
        </h2>
        {(selected || without) && (
          <Button size="sm" kind="ghost" icon={ArrowLeft} disabled={busy} onClick={back}>
            {t("Back")}
          </Button>
        )}
      </div>
      {!selected && !without && (
        <div className="grid min-w-0 grid-cols-1 gap-2">
          {items.map(({ id, name, hint }, index) => {
            const main = !featured && index === 0;
            return (
              <Button
                key={id}
                disabled={busy}
                aria-label={name}
                aria-describedby={group + id}
                kind={main ? "primary" : "plain"}
                className="group h-auto! min-h-11 min-w-0 justify-between! py-2 text-left whitespace-normal! wrap-anywhere"
                onClick={() => choose(id)}
              >
                <span className="min-w-0">
                  {name}
                  <span
                    id={group + id}
                    className={main ? "block text-sm font-normal" : "block text-sm font-normal text-fg2"}
                  >
                    {hint}
                  </span>
                </span>
                <ChevronRight
                  size={16}
                  className="shrink-0 transition-transform duration-150 motion-safe:group-hover:translate-x-0.5 motion-safe:group-focus-visible:translate-x-0.5 motion-reduce:translate-x-0!"
                  aria-hidden
                />
              </Button>
            );
          })}
        </div>
      )}
      {without && !picker.checkingModels && (
        <p className="text-sm text-fg2">
          {t("You can explore without connecting. API keys are billed separately.")}
        </p>
      )}
    </div>
  );
}

// Presence only. The owner still chooses whether to launch a program or sign in.
export function CheckInstallation({ p }: { p: Provider }) {
  const has = useHas("providers.recheck");
  const may = useMay("providers.recheck");
  const client = useQueryClient();
  const [focused, setFocused] = useState(false);
  const result = useRef<HTMLParagraphElement>(null);
  const check = useAction("providers.recheck", {
    quiet: true,
    onSuccess: () => client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const missing = mightFindProgram(p);
  const found = !missing && p.state === "off";
  const status = check.data?.find((item) => item.id === p.id)?.status;
  useLayoutEffect(() => {
    if (found && focused && check.isSuccess) result.current?.focus();
  }, [found, focused, check.isSuccess]);
  if (!has || !may || p.connected || (!missing && (!found || check.isIdle))) return null;
  return (
    <div className="text-sm text-fg2">
      <Button
        // Keep the control visible until focus moves to the result. Hiding it first
        // would send the keyboard back to the start of the document.
        hidden={!missing && !check.isPending && !focused}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        size="sm"
        kind="ghost"
        className="-ml-2 h-auto! min-h-8 max-w-full py-1 whitespace-normal! wrap-anywhere"
        icon={RefreshCw}
        busy={check.isPending}
        onClick={() => check.mutate({ id: p.id })}
      >
        {t("Check for {name} again", { name: p.name })}
      </Button>
      <p ref={result} role="status" tabIndex={-1} className="wrap-anywhere empty:hidden">
        {check.isPending
          ? t("Looking for {name}…", { name: p.name })
          : check.isSuccess &&
            (found
              ? isOpenCode(p)
                ? t("OpenCode was found. Check its models next.")
                : t("{name} was found. Connect it to continue.", { name: p.name })
              : status === "missing"
                ? t("Finish installing {name}, then check again.", { name: p.name })
                : status === "outdated"
                  ? t("Update {name}, then check again.", { name: p.name })
                  : t("Couldn’t confirm the installation. Check again in a moment."))}
      </p>
      {check.error && <ErrorNote error={check.error} />}
    </div>
  );
}
