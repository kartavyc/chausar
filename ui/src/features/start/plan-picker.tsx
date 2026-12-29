import { ArrowLeft, ChevronRight } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Provider } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { isAntigravity } from "./opencode";

export function planName(p: Provider) {
  if (p.custom || p.kind !== "program") return;
  if (p.id === "codex") return t("ChatGPT with Codex");
  if (p.id === "claude") return t("Claude with Claude Code");
  if (isAntigravity(p)) return t("Google AI with Antigravity");
}

/** Only remember which page to show. A restored choice never opens a dialog,
 * accepts a warning, starts a download or signs anyone in. */
export function usePlanPicker(key: string | undefined, list: Provider[], resume: boolean, managed: boolean) {
  const title = useRef<HTMLHeadingElement>(null);
  const moved = useRef(false);
  const storage = key && key + ".plan";
  const [fresh] = useState(!!key && !resume);
  const [choice, set] = useState(() => {
    try {
      return storage && sessionStorage.getItem(storage);
    } catch {
      return null;
    }
  });
  useLayoutEffect(() => {
    if (moved.current) title.current?.focus();
    moved.current = false;
  }, [choice]);
  const plans = fresh
    ? list.filter(
        (p) =>
          planName(p) &&
          (p.state !== "not_installed" || p.fix?.kind === "install" || (p.id === "codex" && managed)),
      )
    : [];
  const selected = plans.find((p) => p.id === choice);
  const without = choice === "without";
  const choose = (id?: string) => {
    moved.current = true;
    set(id);
    if (!storage) return;
    try {
      if (id) sessionStorage.setItem(storage, id);
      else sessionStorage.removeItem(storage);
    } catch {
      // Browsers can block storage. Back still works in this window.
    }
  };
  return { enabled: plans.length > 0, plans, selected, without, choose, title };
}

export function PlanPicker({ picker, busy }: { picker: ReturnType<typeof usePlanPicker>; busy: boolean }) {
  const { selected, without, plans, choose, title } = picker;
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 ref={title} tabIndex={-1} className="scroll-mt-4 rounded-sm font-semibold">
          {selected ? planName(selected) : without ? t("Without an AI plan") : t("Do you have an AI plan?")}
        </h2>
        {(selected || without) && (
          <Button size="sm" kind="ghost" icon={ArrowLeft} disabled={busy} onClick={() => choose()}>
            {t("Back")}
          </Button>
        )}
      </div>
      {!selected && !without && (
        <div className="grid gap-2">
          {[
            ...plans.map((p) => ({ id: p.id, name: planName(p) })),
            { id: "without", name: t("No AI plan") },
          ].map(({ id, name }) => (
            <Button
              key={id}
              disabled={busy}
              className="h-auto! min-h-11 justify-between! py-2 text-left whitespace-normal!"
              onClick={() => choose(id)}
            >
              {name}
              <ChevronRight size={16} className="shrink-0 text-fg2" aria-hidden />
            </Button>
          ))}
        </div>
      )}
      {without && (
        <p className="text-sm text-fg2">
          {t("You can look around for free. API keys are billed separately.")}
        </p>
      )}
      {selected && !selected.connected && !isAntigravity(selected) && (
        <p className="text-sm text-fg2">
          {t(
            "Signing in or connecting can send one test without your chats or files. Your first connection becomes the usual AI across workspaces.",
          )}
        </p>
      )}
    </div>
  );
}
