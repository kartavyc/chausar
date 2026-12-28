/**
 * A program with tools of its own (Codex, Hermes, OpenCode) asks before it runs, changes or
 * deletes something (`runs.own_tool`). The card says it in words: the command as it will run, the
 * folder, the files, and whether Chausar keeps the program shut in. All the rest the program sent
 * is under "More details", as a list, because a yes covers all of it.
 */
import { useState } from "react";
import type { OwnAct } from "@/contracts";
import { t, tn } from "@/i18n";
import { Button, StateIcon, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { type Leaf, Readable, leaves } from "./readable";

export const OWN = "runs.own_tool";

const record = (v: unknown): Record<string, unknown> =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};

type Diff = { path: string; before?: string; after?: string };

/** What the program sent, split into what the card names and all that is left. */
export function ownParts(act: OwnAct) {
  const r = record(act.request);
  const raw = record(r.rawInput);
  const folder = typeof raw.cwd === "string" ? raw.cwd : typeof r.cwd === "string" ? r.cwd : undefined;
  const content = Array.isArray(r.content) ? r.content.map(record) : [];
  const diffs: Diff[] = content
    .filter((c) => c.type === "diff" && typeof c.path === "string")
    .map((c) => ({
      path: String(c.path),
      before: typeof c.oldText === "string" ? c.oldText : undefined,
      after: typeof c.newText === "string" ? c.newText : undefined,
    }));
  const named = new Set(act.paths);
  // Taken out because the card already says them: the command, the folder, the files and their changes.
  const rest: Record<string, unknown> = { ...r };
  if (raw.command !== undefined || raw.cwd !== undefined) {
    const { command: _c, cwd: _w, ...more } = raw;
    rest.rawInput = more;
  }
  delete rest.cwd;
  rest.content = content.filter((c) => c.type !== "diff");
  if (Array.isArray(r.locations))
    rest.locations = r.locations
      .map(record)
      .map(({ path, ...more }) => (typeof path === "string" && named.has(path) ? more : { path, ...more }));
  // The kind and title say again what the first line says.
  delete rest.kind;
  if (typeof r.title === "string" && r.title === act.what) delete rest.title;
  const more: Leaf[] = leaves(rest);
  return { folder, diffs, more };
}

export function OwnRequest({ act, runId, all }: { act: OwnAct; runId?: string; all?: boolean }) {
  const { folder, diffs, more } = ownParts(act);
  const [open, setOpen] = useState(Boolean(all));
  const changing = new Set(diffs.map((d) => d.path));
  const files = act.paths.filter((p) => !changing.has(p));
  return (
    <div className="flex flex-col gap-3">
      {act.kind === "command" ? (
        <div>
          <p className="mb-1 text-sm text-mute">{t("The command it asked to run")}</p>
          <pre className="rounded-md bg-inner px-3 py-2.5 font-mono text-sm whitespace-pre-wrap wrap-anywhere">
            {act.what}
          </pre>
        </div>
      ) : act.kind === "unknown" ? (
        <div>
          <p className="mb-1 text-sm text-mute">{t("What it asks to do")}</p>
          <p className="rounded-md bg-inner px-3 py-2.5 wrap-anywhere">{act.what}</p>
        </div>
      ) : null}
      {folder && (
        <p className="text-sm">
          <span className="text-mute">{t("In the folder")}</span>{" "}
          <span className="font-mono wrap-anywhere">{folder}</span>
        </p>
      )}
      {files.length > 0 && (
        <div>
          <p className="mb-1 text-sm text-mute">
            {act.kind === "delete"
              ? tn(files.length, "The file it would delete", "The {n} files it would delete")
              : act.kind === "change"
                ? tn(files.length, "The file it would change", "The {n} files it would change")
                : tn(files.length, "The file it names", "The {n} files it names")}
          </p>
          <ul className="flex flex-col gap-0.5 font-mono text-sm">
            {files.map((p) => (
              <li key={p} className="wrap-anywhere">
                {p}
              </li>
            ))}
          </ul>
        </div>
      )}
      {diffs.map((d) => (
        <Change key={d.path} diff={d} all={all} />
      ))}
      <p className="flex items-start gap-1.5 text-sm">
        <StateIcon tone={act.confined ? "done" : "needs"} className="mt-0.5" />
        <span className={cx(!act.confined && "font-medium")}>
          {act.confined
            ? t("{program} is shut in its work folder: it cannot reach your other files or sign-ins.", {
                program: act.program,
              })
            : t("Nothing holds {program} in: this could reach anything you can reach on this computer.", {
                program: act.program,
              })}
        </span>
      </p>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        {more.length > 0 && !all && (
          <button
            type="button"
            className="text-sm text-mute underline decoration-line-strong underline-offset-2 hover:text-fg"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? t("Hide details") : t("More details")}
          </button>
        )}
        {runId && (
          <button
            type="button"
            className="text-sm text-mute underline decoration-line-strong underline-offset-2 hover:text-fg"
            onClick={() => openPanel("run", runId)}
          >
            {t("The work it is part of")}
          </button>
        )}
      </div>
      {open && more.length > 0 && <Readable items={more} />}
    </div>
  );
}

/** One file it would write: what is there now and what would be there after. */
function Change({ diff, all }: { diff: Diff; all?: boolean }) {
  const [open, setOpen] = useState(Boolean(all));
  const long = (s?: string) => Boolean(s && (s.length > 420 || s.split("\n").length > 7));
  const big = long(diff.before) || long(diff.after);
  return (
    <div>
      <p className="mb-1 text-sm">
        <span className="text-mute">{diff.before ? t("It would change") : t("It would write")}</span>{" "}
        <span className="font-mono wrap-anywhere">{diff.path}</span>
      </p>
      <div className="flex flex-col gap-1.5">
        {diff.before && (
          <Text label={t("Now")} text={diff.before} clamp={big && !open} className="text-fg2" />
        )}
        {diff.after !== undefined && (
          <Text
            label={diff.before ? t("After") : t("It would hold")}
            text={diff.after}
            clamp={big && !open}
          />
        )}
      </div>
      {big && !all && (
        <Button kind="ghost" size="sm" className="-ml-2.5 mt-1" onClick={() => setOpen(!open)}>
          {open ? t("Show less") : t("Show all of it")}
        </Button>
      )}
    </div>
  );
}

function Text({
  label,
  text,
  clamp,
  className,
}: {
  label: string;
  text: string;
  clamp: boolean;
  className?: string;
}) {
  return (
    <div className="rounded-md bg-inner px-3 py-2">
      <p className="mb-0.5 text-xs text-mute">{label}</p>
      <pre
        className={cx(
          "font-mono text-sm whitespace-pre-wrap wrap-anywhere",
          clamp && "line-clamp-6",
          className,
        )}
      >
        {text || t("(empty)")}
      </pre>
    </div>
  );
}
