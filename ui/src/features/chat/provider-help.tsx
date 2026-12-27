/** Provider updates are observations, not Chausar runs. Never display raw tool
 * input, child messages, provider-generated Markdown or a claimed result. */
import { ChevronDown, Network } from "lucide-react";
import { useState } from "react";
import type { ToolPart } from "@/engine";
import { t, tn } from "@/i18n";
import { cx, StateIcon, type Tone } from "@/kit";

type Data = Record<string, unknown>;
const data = (v: unknown): Data => (v && typeof v === "object" && !Array.isArray(v) ? (v as Data) : {});

export function isProviderHelper(s: ToolPart) {
  // Older Claude replies used the generic tool renderer with private prompts.
  const input = data(s.input);
  return (
    s.name === "provider_helper" ||
    (s.name === "helper" && "prompt" in input && ("subagent_type" in input || "description" in input))
  );
}

function title(x: Data) {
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
export function ProviderHelp({ step }: { step: ToolPart }) {
  const [open, toggle] = useState(false);
  const x = step.name === "provider_helper" ? data(step.input) : {};
  const recent = Array.isArray(x.actions) ? x.actions.slice(-8).map(action).filter(Boolean) : [];
  const count =
    typeof x.calls === "number" && Number.isSafeInteger(x.calls) && x.calls > 0 ? x.calls : recent.length;
  const [status, tone] = state(step, x.status);
  const last = recent.at(-1);
  const name = [title(x), role(x.role)].filter(Boolean).join(" · ");
  return (
    <div className="my-2 min-w-0 rounded-xl border border-line bg-surface text-sm">
      <button
        type="button"
        onClick={() => toggle(!open)}
        aria-expanded={open}
        className="flex w-full min-w-0 items-center gap-2 rounded-xl px-3 py-2 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus"
      >
        <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-inner">
          <Network size={17} aria-hidden />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block font-medium wrap-anywhere">{name}</span>
          <span className="flex flex-wrap items-center gap-x-2 text-xs text-fg2" aria-live="polite">
            <span className="inline-flex items-center gap-1">
              <StateIcon tone={tone} size={13} />
              {status}
            </span>
            {count > 0 && <span>{tn(count, "1 tool call", "{n} tool calls")}</span>}
            {last && <span>{last}</span>}
          </span>
        </span>
        <ChevronDown size={15} aria-hidden className={cx("shrink-0 text-mute", open && "rotate-180")} />
      </button>
      {open && (
        <div className="space-y-2 border-t border-line px-3 py-3">
          {recent.length > 0 ? (
            <>
              <h4 className="font-medium">{t("Recent actions")}</h4>
              <ol className="nums space-y-1 text-fg2">
                {recent.map((label, i) => (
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
      )}
    </div>
  );
}
