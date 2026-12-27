import { useLayoutEffect, useRef, useState } from "react";
import type { Approval } from "@/contracts";
import { useWorkspace, useCurrentServer, useCall, useHasAll, useStatus } from "@/engine";
import { openPanel } from "@/shell/panel";
import { useOwner, useMay } from "@/shell/role";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { isOrdinaryFileWrite } from "./who";
import { ShownItem } from "./shown";
import { keepAnswered } from "./waiting";

const hash = /^[0-9a-f]{64}$/;
const odd = /[\p{Cf}\uFFFD]/u;
const limit = 10;
// Only complete, plain text changes in the workspace. Leave linked folders,
// hidden text, binaries, reply attachments and unfamiliar formats to their cards.
export function localText(a: Approval, ws: string) {
  const f = a.facts;
  if (
    !isOrdinaryFileWrite(a) ||
    a.workspace_id !== ws ||
    a.state !== "pending" ||
    a.expires_at <= Date.now() ||
    !hash.test(f.bound ?? "") ||
    (f.effect && f.effect !== "write") ||
    f.amount ||
    f.account ||
    f.recipient ||
    f.recipients?.length ||
    f.place ||
    f.connector ||
    !f.shown
  )
    return;
  const i = a.input as Record<string, unknown>;
  if (
    !i ||
    typeof i !== "object" ||
    Object.keys(i).some((k) => !["path", "text", "expect_version", "attach_to_reply"].includes(k)) ||
    i.attach_to_reply
  )
    return;
  if (
    typeof i.path !== "string" ||
    !i.path ||
    typeof i.text !== "string" ||
    i.path.includes("\\") ||
    i.path.includes(":") ||
    i.path.split("/").some((x) => !x || x.startsWith(".") || x.trim() !== x) ||
    /^linked(?:\/|$)/i.test(i.path)
  )
    return;
  const [where, status, written, text, after] = f.shown;
  if (
    f.shown.length !== 5 ||
    where?.label !== "Where" ||
    where.text !== i.path ||
    written?.label !== "Written" ||
    !hash.test(written.digest ?? "") ||
    text?.label !== "Text" ||
    text.text !== i.text ||
    after?.label !== "After your yes" ||
    f.shown.some((x) => x.written || x.warning || x.display || odd.test(x.text) || odd.test(x.before ?? ""))
  )
    return;
  if (!(
    (status?.label === "It is" && text.before == null) ||
    (status?.label === "Size" && status.before && text.before != null)
  ))
    return;
  if (text.text.length + (text.before?.length ?? 0) > 16384) return;
  return i.path;
}
type Change = { request: Approval; path: string };
export function batches(list: Approval[], ws: string) {
  const groups = new Map<string, Change[]>();
  for (const request of list) {
    const actor = request.actor;
    if (actor.kind !== "agent" || !actor.run_id || !actor.agent_id) continue;
    const path = localText(request, ws);
    if (!path) continue;
    const key = JSON.stringify([actor.agent_id, actor.run_id]);
    const group = groups.get(key) ?? [];
    if (
      group.length >= limit ||
      group.some(
        (x) =>
          x.request.id === request.id || x.path.normalize().toLowerCase() === path.normalize().toLowerCase(),
      )
    )
      continue;
    group.push({ request, path });
    groups.set(key, group);
  }
  return Array.from(groups.values()).filter((g) => g.length > 1);
}

export function FileBatches({ list }: { list: Approval[] }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const may = useMay("approvals.answer");
  const owner = useOwner();
  const has = useHasAll(["approvals.get", "approvals.answer", "approvals.preview"]);
  const status = useStatus();
  if (!owner || !may || !has || status.state !== "online") return null;
  return <Groups key={JSON.stringify([server.id, ws.id])} ws={ws.id} list={list} />;
}

function Groups({ ws, list }: { ws: string; list: Approval[] }) {
  const who = useWho();
  // Preview checks never change the stored request. Leave only the stale
  // version out until a fresh binding arrives, keeping its own card available.
  const [stale, setStale] = useState(new Map<string, string>());
  const isStale = (a: Approval) => stale.has(a.id) && stale.get(a.id) === a.facts.bound;
  const [selection, freeze] = useState<{ name: string; files: Change[] }>();
  return (
    <>
      {list.map((a) => {
        if (!isStale(a)) return null;
        const file = localText(a, ws);
        if (!file) return null;
        return (
          <div
            key={a.id}
            className="mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-4"
          >
            <p className="min-w-0 flex-1 basis-48 text-sm wrap-anywhere">
              {t("{file} changed. The original request is now separate.", { file })}
            </p>
            <Button onClick={() => openPanel("approval", a.id)}>{t("Review separately")}</Button>
          </div>
        );
      })}
      {batches(
        list.filter((a) => !isStale(a)),
        ws,
      ).map((files) => {
        const first = files[0]!.request;
        const name = who.actor(first.actor, { asking: true });
        return (
          <div
            key={first.id}
            className="mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-4"
          >
            <div className="min-w-0 flex-1 basis-48 wrap-anywhere">
              <h2 className="font-medium">
                {t("{name} asked to write {n} text files", { name, n: files.length })}
              </h2>
              <p className="mt-1 text-sm text-fg2">
                {t("Review these together or answer each request below.")}
              </p>
            </div>
            <Button onClick={() => freeze({ name, files })}>
              {t("Review {n} files", { n: files.length })}
            </Button>
          </div>
        );
      })}
      {selection && (
        <Review
          {...selection}
          ws={ws}
          close={() => freeze(undefined)}
          separate={(id, bound) => setStale((old) => new Map(old).set(id, bound))}
        />
      )}
    </>
  );
}
function Review({
  files,
  ws,
  name,
  close,
  separate,
}: {
  files: Change[];
  ws: string;
  name: string;
  close: () => void;
  separate: (id: string, bound: string) => void;
}) {
  const call = useCall();
  const active = useRef(true);
  const started = useRef(false);
  const [phase, set] = useState<"ready" | "checking" | "writing" | "stopped" | "done">("ready");
  const [count, completed] = useState(0);
  const [at, show] = useState("");
  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const busy = phase === "checking" || phase === "writing";
  function stop() {
    active.current = false;
    close();
  }
  const same = (a: Approval, b: Approval) =>
    a.id === b.id &&
    a.workspace_id === b.workspace_id &&
    a.facts.bound === b.facts.bound &&
    a.actor.kind === "agent" &&
    b.actor.kind === "agent" &&
    a.actor.agent_id === b.actor.agent_id &&
    a.actor.run_id === b.actor.run_id;
  async function verify({ request, path }: Change) {
    if (!active.current) return false;
    show(path);
    const fresh = await call("approvals.get", { id: request.id });
    return (
      active.current &&
      same(request, fresh) &&
      request.updated_at === fresh.updated_at &&
      localText(fresh, ws) === path
    );
  }
  async function submit() {
    if (started.current || !active.current) return;
    started.current = true;
    set("checking");
    try {
      // Catch changes to even the last file before approving the first.
      for (const file of files) {
        if (!(await verify(file))) throw new Error();
        const { id, input, facts } = file.request;
        const preview = await call("approvals.preview", { id, input });
        if (preview.bound !== facts.bound) {
          if (active.current && facts.bound) separate(id, facts.bound);
          throw new Error();
        }
      }
      set("writing");
      for (const file of files) {
        const a = file.request;
        if (!(await verify(file)) || !active.current) throw new Error();
        // The engine rechecks the current bytes and version against the frozen
        // bound. Never send a replacement input or ask for standing permission.
        let result = await call("approvals.answer", {
          id: a.id,
          approve: true,
          seen: a.facts.bound,
          remember: "no",
        });
        const until = Date.now() + 10000;
        while (active.current && result.state === "approved" && Date.now() < until) {
          await new Promise((done) => window.setTimeout(done, 180));
          if (!active.current) return;
          result = await call("approvals.get", { id: a.id });
        }
        if (!active.current) return;
        if (!same(a, result) || result.state !== "done") throw new Error();
        keepAnswered(result);
        completed((n) => n + 1);
      }
      set("done");
    } catch {
      if (active.current) set("stopped");
    }
  }
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => {
        if (!o) stop();
      }}
      title={t("Review file changes")}
      about={t(
        "{name} · Review the changes, then approve them together at the end. Future requests stay separate.",
        { name },
      )}
      actions={
        <>
          {phase !== "ready" && (
            <p role="status" className="min-w-0 flex-1 text-sm">
              {t("{n} of {total} writes confirmed", { n: count, total: files.length })}
            </p>
          )}
          <Button onClick={stop}>
            {busy ? t("Stop after this file") : phase === "ready" ? t("Cancel") : t("Close")}
          </Button>
        </>
      }
    >
      <ol className="space-y-4">
        {files.map(({ request, path }, i) => (
          <li key={request.id} className="rounded-lg border border-line bg-inner p-3">
            <h3 className="mb-2 font-medium wrap-anywhere">
              <bdi>
                {i + 1}. {path}
              </bdi>
            </h3>
            <dl className="space-y-1.5 text-sm">
              {request.facts.shown!.map((item) => (
                <ShownItem key={item.label} item={item} header all />
              ))}
            </dl>
          </li>
        ))}
      </ol>
      {phase === "stopped" && (
        <div role="alert" className="mt-3 rounded-lg bg-inner p-3 wrap-anywhere">
          {t("Stopped at {file}. Check individual requests before continuing. Earlier changes are kept.", {
            file: at,
          })}
        </div>
      )}

      {phase === "ready" && (
        <div className="mt-4 flex justify-end">
          <Button kind="primary" onClick={() => void submit()}>
            {t("Approve these {n} writes once", { n: files.length })}
          </Button>
        </div>
      )}
    </Dialog>
  );
}
