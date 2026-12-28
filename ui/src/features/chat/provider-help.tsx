/** Provider updates are observations, not Chausar runs. Never display raw tool
 * input, child messages, provider-generated Markdown or a claimed result. */
import { ArrowRight, ChevronDown, Network } from "lucide-react";
import { createContext, use, useState } from "react";
import { type ToolPart, useHas } from "@/engine";
import { t, tn } from "@/i18n";
import { cx, StateIcon, type Tone } from "@/kit";
import { openPanel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { useMay } from "@/shell/role";
import { type ProviderReply, reportData } from "./provider-help-source";
import { usePanelChat } from "./side-panel-chat";

function title(x: ReturnType<typeof reportData>) {
  switch (x.provider) {
    case "claude":
      return t("Claude helper");
    case "acp":
      return t("ACP helper");
    case "codex":
      return t("Codex helper");
    default:
      return t("Provider helper");
  }
}
function role(x: unknown) {
  switch (x) {
    case "explore":
      return t("Research");
    case "plan":
      return t("Planning");
    case "review":
      return t("Review");
    case "worker":
      return t("Worker");
  }
}
function action(x: unknown) {
  switch (x) {
    case "read":
      return t("Read a file");
    case "search":
      return t("Search files");
    case "edit":
      return t("Edit a file");
    case "web":
      return t("Look online");
    case "command":
      return t("Run a command");
    case "tool":
      return t("Use a tool");
  }
}

function state(s: ToolPart, status: unknown): [string, Tone] {
  if (s.state === "interrupted" || status === "stopped") return [t("Updates stopped"), "quiet"];
  if (s.state === "failed") return [t("Reported a failure"), "trouble"];
  if (s.state === "running") return [status === "pending" ? t("Starting") : t("Working"), "working"];
  if (s.state === "done" && status === "done") return [t("Reported finished"), "done"];
  if (status === "launched") return [t("Launch reported"), "quiet"];
  return [t("No final update"), "quiet"];
}
export function providerHelpSummary(step: ToolPart) {
  const x = step.name === "provider_helper" ? reportData(step.input) : {};
  const recent = Array.isArray(x.actions) ? x.actions.slice(-8).map(action).filter(Boolean) : [];
  const count =
    typeof x.calls === "number" && Number.isSafeInteger(x.calls) && x.calls > 0 ? x.calls : recent.length;
  const [status, tone] = state(step, x.status);
  const name = [title(x), role(x.role)].filter(Boolean).join(" · ");
  return { recent, count, status, tone, name };
}

type Summary = ReturnType<typeof providerHelpSummary>;

/** The related thread rendered in a conversation tab can also open helper details. */
export const ProviderHelpThread = createContext<string | null | undefined>(undefined);

export function ProviderHelp({ step, source }: { step: ToolPart; source?: ProviderReply }) {
  const [open, toggle] = useState(false);
  const current = usePanelChat();
  const allowed = useMay("messages.get");
  const supported = useHas("messages.get");
  const thread = use(ProviderHelpThread);
  const tools = usePanelNotes();
  const beside = source && source.chat === thread && tools && (tools.kept || !tools.full);
  const opensPanel = current && source && allowed && supported && (source.chat === current || beside);
  const checking = !!source && thread === null;
  const openReport = () => {
    if (opensPanel) {
      if (beside && !tools.kept) tools.toggle();
      openPanel("provider-helper", [current, source.chat, source.message, source.index].join(":"));
    } else toggle(!open);
  };
  const summary = providerHelpSummary(step);
  const { name, recent } = summary;
  const last = recent.at(-1);
  return (
    <div className="my-2 min-w-0 rounded-xl border border-line bg-surface text-sm">
      <button
        type="button"
        disabled={checking}
        onClick={openReport}
        aria-expanded={opensPanel ? undefined : open}
        className="flex w-full min-w-0 items-center gap-2 rounded-xl px-3 py-2 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus"
      >
        <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-inner">
          <Network size={17} aria-hidden />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block font-medium wrap-anywhere">{name}</span>
          <HelperStatus summary={summary} last={last} />
        </span>
        {opensPanel ? (
          <ArrowRight size={15} aria-hidden className="shrink-0 text-mute" />
        ) : (
          <ChevronDown size={15} aria-hidden className={cx("shrink-0 text-mute", open && "rotate-180")} />
        )}
      </button>
      {open && !opensPanel && (
        <div className="border-t border-line px-3 py-3">
          <ProviderHelpDetails summary={summary} inline />
        </div>
      )}
    </div>
  );
}

function HelperStatus({ summary, last }: { summary: Summary; last?: string }) {
  const { count, status, tone } = summary;
  return (
    <span className="flex flex-wrap items-center gap-x-2 text-xs text-fg2" aria-live="polite">
      <span className="inline-flex items-center gap-1">
        <StateIcon tone={tone} size={13} />
        {status}
      </span>
      {count > 0 && <span>{tn(count, "1 tool call", "{n} tool calls")}</span>}
      {last && <span>{last}</span>}
    </span>
  );
}

export function ProviderHelpDetails({ summary, inline }: { summary: Summary; inline?: boolean }) {
  return (
    <div className="space-y-2 text-sm">
      {!inline && <HelperStatus summary={summary} />}
      {summary.recent.length > 0 ? (
        <>
          <h3 className="font-medium">{t("Recent actions")}</h3>
          <ol className="nums space-y-1 text-fg2">
            {summary.recent.map((label, i) => (
              <li key={i} className="flex items-center gap-2">
                <span className="size-1.5 shrink-0 rounded-full bg-line-strong" aria-hidden />
                {label}
              </li>
            ))}
          </ol>
        </>
      ) : (
        <p className="text-fg2">{t("No action details reported.")}</p>
      )}
      <p className="text-xs text-mute">
        {t("Last update from the provider. Check the answer or files to verify the work.")}
      </p>
    </div>
  );
}
