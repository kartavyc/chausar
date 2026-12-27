import { useLayoutEffect, useRef, useState } from "react";
import type { Effect } from "@/contracts";
import {
  type OpName,
  EngineError,
  asError,
  useCall,
  useCurrentServer,
  useOperations,
  useWorkspace,
} from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { useMay, useRole } from "@/shell/role";
import { Link } from "@/shell/router";
import { Button } from "../button";
import { confirm } from "../overlay";
import { StateLabel } from "../status";
import { toastError } from "../toast";
import { show } from "./cells";
import type { Press } from "./spec";

type Item = { title: string; to?: string; state?: string };
type Result = { title: string; rows?: Item[]; total?: number; locked: boolean; uncertain?: boolean };
const object = (o: unknown): Record<string, unknown> | undefined =>
  o && typeof o === "object" && !Array.isArray(o) ? (o as Record<string, unknown>) : undefined;

// Use only fields intentionally visible on the destination screens. In particular a tool may
// return secrets, HTML, private context or an operation of its own. Never render those here.
function present(op: string, output: unknown): Pick<Result, "rows" | "total"> {
  const task = ["tasks.create", "tasks.delegate", "tasks.update", "tasks.get", "tasks.list"].includes(op);
  const record = op === "objects.query";
  const list = op === "conversations.list" || op === "agents.list";
  if (!task && !record && !list) return {};
  const response = object(output);
  const data = record ? response?.rows : Array.isArray(output) ? output : [output];
  if (!Array.isArray(data)) return {};
  const rows: Item[] = data.slice(0, 50).flatMap((value) => {
    const row = object(value);
    if (!row) return [];
    const title = op === "agents.list" ? row.name : row.title;
    if (typeof title !== "string") return [];
    const id = typeof row.id === "string" && /^[a-z0-9_]+$/i.test(row.id) ? row.id : null;
    const to = id
      ? task
        ? "/work?panel=task:" + id
        : record
          ? "/records?panel=entry:" + id
          : op === "agents.list"
            ? "/agents/" + id
            : "/chat/" + id
      : undefined;
    return [
      {
        title:
          op === "agents.list"
            ? agentName({ name: title, lead: row.lead === true }, { always: true })
            : cleanText(title).slice(0, 300) || t("Untitled"),
        to,
        state: task && typeof row.state === "string" ? row.state : undefined,
      },
    ];
  });
  return { rows, total: record && typeof response?.total === "number" ? response.total : data.length };
}

function Receipt({ result, onReset }: { result: Result; onReset: () => void }) {
  const { rows, total, title, uncertain, locked } = result;
  return (
    <div className="mt-2 min-w-0 rounded-lg border bg-surface p-3 text-left text-sm" role="status">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-medium">{title}</span>
        {!uncertain && (
          <Button type="button" size="sm" kind="ghost" onClick={onReset}>
            {locked ? t("Start another") : t("Dismiss")}
          </Button>
        )}
      </div>
      {uncertain && (
        <Link className="underline" to="/activity">
          {t("Check activity")}
        </Link>
      )}
      {rows && (
        <div className="mt-1 text-xs text-mute">
          {total !== rows.length
            ? t("Showing {n} of {total}", { n: rows.length, total: total ?? 0 })
            : tn(rows.length, "One result", "{n} results")}
        </div>
      )}
      {rows && rows.length > 0 && (
        <ul className="mt-1 max-h-56 divide-y overflow-y-auto">
          {rows.map((row, i) => (
            <li className="flex items-center justify-between gap-2 py-1.5 wrap-anywhere" key={i}>
              {row.to ? (
                <Link to={row.to} className="text-accent-text hover:underline">
                  {row.title}
                </Link>
              ) : (
                row.title
              )}
              {row.state && <StateLabel state={row.state} />}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

const localTask = (p: Press) =>
  p.op === "tasks.create" && Object.keys(p.input).every((k) => k === "title" || k === "brief");
const review = (effect: Effect, p: Press) => effect !== "read" && !(effect === "write" && localTask(p));
const changed = () =>
  new EngineError({ code: "conflict", message: t("This action changed. Review it again.") });

export function useRun(press: Press) {
  const call = useCall();
  const { data: ops } = useOperations();
  const [busy, setBusy] = useState(false);
  const [saved, save] = useState<{ key: string; value: Result } | null>(null);
  const pending = useRef(false);
  const may = useMay(press.op as OpName);
  const role = useRole();
  const server = useCurrentServer();
  const ws = useWorkspace();
  const context = JSON.stringify([server.id, ws.id, role, may, press]);
  const result = saved?.key === context ? saved.value : null;
  const setResult = (value: Result | null) => save(value ? { key: context, value } : null);
  const current = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const controller = new AbortController();
    current.current = controller;
    return () => controller.abort();
  }, [context]);
  const op = ops?.get(press.op);
  const label = op ? said(op.title) : undefined;
  const reason = !op
    ? t("This button needs something Chausar does not have yet.")
    : !may
      ? t("You don’t have access to this action.")
      : undefined;
  const run = async (input: Press["input"], prefilled = false) => {
    const controller = current.current;
    if (!controller || !op || !may || pending.current || result?.locked) return;
    pending.current = true;
    setBusy(true);
    setResult(null);
    let submitted = false;
    const p = { op: press.op, input };
    const check = async () => {
      const checked = await call(
        "view.check",
        { spec: { type: "button", label: op.title, press: p } },
        controller.signal,
      );
      if (
        checked.type !== "button" ||
        checked.press.op !== p.op ||
        !checked.press.effect ||
        checked.press.effect === "admin"
      )
        throw changed();
      return { effect: checked.press.effect, summary: checked.press.does };
    };
    try {
      // The completed form can be more powerful than the original blank one. Check the exact
      // request again after the user has reviewed it, and never use an agent's title as consent.
      const actual = await check();
      if (controller.signal.aborted) return;
      if (
        review(actual.effect, p) ||
        review(op.effect, p) ||
        (actual.effect === "write" && (prefilled || Object.keys(press.input).length > 0))
      ) {
        const yes = await confirm({
          title: said(op.title),
          about: (
            <span className="block max-h-64 overflow-auto whitespace-pre-wrap wrap-anywhere">
              {actual.summary && actual.summary !== op.title && (
                <span className="mb-2 block">{said(actual.summary)}</span>
              )}
              {Object.entries(input).map(([k, v]) => (
                <span key={k} className="block">
                  <strong>{k}</strong> · {show(v)}
                </span>
              ))}
            </span>
          ),
          action: said(op.title),
          danger: actual.effect === "delete",
        });
        if (!yes || controller.signal.aborted) return;
        const again = await check();
        if (again.effect !== actual.effect || again.summary !== actual.summary) throw changed();
      }
      if (controller.signal.aborted) return;
      submitted = true;
      const output = await call(p.op as OpName, p.input as never);
      if (!controller.signal.aborted)
        setResult({
          title: said(op.title) + " · " + t("Done"),
          locked: actual.effect !== "read" && actual.effect !== "fetch",
          ...present(p.op, output),
        });
    } catch (error) {
      if (controller.signal.aborted) return;
      const e = asError(error);
      if (submitted && ["uncertain", "timeout"].includes(e.code)) {
        setResult({
          title: t("The result is unclear. Check activity before trying again."),
          locked: true,
          uncertain: true,
        });
      } else toastError(e);
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return {
    run,
    busy,
    label,
    reason,
    locked: result?.locked,
    receipt: result ? <Receipt result={result} onReset={() => setResult(null)} /> : null,
  };
}
