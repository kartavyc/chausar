import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Workspace, WorkspaceKind } from "@/contracts";
import { Engine, asError, useCurrentServer, useWorkspace } from "@/engine";
import type { Server } from "@/engine/servers";
import { locationName, useComputerBindings } from "@/features/agents/computer-keys";
import { openComputerWorkspace } from "@/features/agents/open-computer";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "@/kit/button";
import { Field, Select } from "@/kit/field";
import { Dialog } from "@/kit/overlay";
import { ui } from "@/shell/layout";
import { may } from "@/shell/role";
import { maySearchHost, searchTimeout } from "@/shell/search-hosts";
import { WorkspaceFields } from "@/shell/workspace-dialog";

type Phase = "loading" | "unavailable" | "denied" | "ready";

/** What this device may do is that computer's own answer, never carried over from this one. */
export async function mayCreateOn(engine: Engine, signal: AbortSignal) {
  const [me, ops] = await Promise.all([
    engine.call("people.me", {}, { signal }),
    engine.call("system.operations", {}, { signal }),
  ]);
  return may(me, "workspaces.create") && ops.some((o) => o.name === "workspaces.create");
}

/** Ask the chosen computer, and only that one, whether this device may create a workspace there. */
function useComputerAccess(server: Server | undefined) {
  const engine = useMemo(() => server && new Engine(server), [server]);
  const [report, setReport] = useState<{ engine: Engine; phase: Phase }>();
  const retry = useRef<() => void>(undefined);
  useLayoutEffect(() => {
    if (!engine || !server) return;
    let request: AbortController | undefined;
    const say = (phase: Phase) => setReport({ engine, phase });
    const slow = setTimeout(() => say("unavailable"), searchTimeout);
    const check = async () => {
      request?.abort();
      const pass = (request = new AbortController());
      const signal = AbortSignal.any([pass.signal, AbortSignal.timeout(searchTimeout)]);
      try {
        const allowed = await mayCreateOn(engine, signal);
        if (!signal.aborted && maySearchHost(engine, server)) say(allowed ? "ready" : "denied");
      } catch {
        if (!pass.signal.aborted) say("unavailable");
      }
    };
    const offStatus = engine.onStatus(() => {
      if (engine.status.state === "online") {
        clearTimeout(slow);
        say("loading");
        void check();
      } else if (engine.status.state === "denied" || engine.status.attempt > 0) {
        request?.abort();
        say("unavailable");
      }
    });
    // A role can change while the dialog is open.
    const offEvent = engine.onEvent((e) => {
      if (engine.status.state === "online" && e.topic === "devices") {
        say("loading");
        void check();
      }
    });
    retry.current = () => {
      if (engine.status.state === "denied") return;
      say("loading");
      if (engine.status.state === "online") void check();
      else engine.retryNow();
    };
    engine.open();
    return () => {
      request?.abort();
      clearTimeout(slow);
      offStatus();
      offEvent();
      engine.close();
    };
  }, [engine, server]);
  return {
    engine,
    phase: report && report.engine === engine ? report.phase : ("loading" as Phase),
    retry: () => retry.current?.(),
  };
}

type Unknown = { name: string; kind: WorkspaceKind; before: string[] };

/**
 * A request whose answer was lost may still have been carried out. Only a workspace that was not
 * there before, with the same name and kind, counts as the one asked for.
 */
export function findCreated(spaces: Workspace[], asked: Unknown) {
  return spaces.find(
    (w) =>
      w.state === "active" && w.name === asked.name && w.kind === asked.kind && !asked.before.includes(w.id),
  );
}

export function WorkspaceElsewhere({ onClose }: { onClose: () => void }) {
  const here = useCurrentServer();
  const space = useWorkspace();
  const others = useComputerBindings().flatMap(({ server }) => (server.id === here.id ? [] : [server]));
  // With more than one, nothing is chosen for the person: a removed choice never moves to another.
  const [picked, pick] = useState(others.length === 1 ? others[0]!.id : undefined);
  const server = others.find((s) => s.id === picked);
  const { engine, phase, retry } = useComputerAccess(server);
  const [name, setName] = useState("");
  const [kind, setKind] = useState<WorkspaceKind>("business");
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const [failure, setFailure] = useState<string>();
  const [unknown, setUnknown] = useState<Unknown>();
  const [made, setMade] = useState<Workspace>();
  // An answer for a computer no longer shown must not move this window.
  const shown = useRef<Engine>(undefined);
  useLayoutEffect(() => {
    shown.current = engine;
    return () => void (shown.current = undefined);
  }, [engine]);

  function open(w: Workspace) {
    if (!engine || !server) return;
    if (document.querySelector("[data-chat-recording],[data-draft-busy]"))
      return setFailure(t("Finish recording or sending your draft before opening another workspace."));
    if (
      !maySearchHost(engine, server) ||
      !openComputerWorkspace({ server: here, workspace: space.id }, server, w.id)
    )
      return setFailure(t("Chausar could not open it yet. Try again."));
    ui.set((v) => ({ ...v, nav: false }));
    onClose();
  }

  async function run(work: (on: Engine) => Promise<void>) {
    if (!engine || phase !== "ready" || pending.current) return;
    pending.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      await work(engine);
    } catch (e) {
      if (shown.current === engine) setFailure(said(asError(e).message));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  const create = () =>
    run(async (on) => {
      const asked = { name: name.trim(), kind };
      if (!asked.name || unknown || made) return;
      const read = await on.call("workspaces.list", {}, { signal: AbortSignal.timeout(searchTimeout) });
      if (shown.current !== on) return;
      try {
        const w = await on.call("workspaces.create", asked);
        if (shown.current !== on) return;
        setMade(w);
        open(w);
      } catch (e) {
        if (!["uncertain", "timeout"].includes(asError(e).code)) throw e;
        if (shown.current === on) setUnknown({ ...asked, before: read.map((w) => w.id) });
      }
    });

  const look = () =>
    run(async (on) => {
      if (!unknown) return;
      const spaces = await on.call("workspaces.list", {}, { signal: AbortSignal.timeout(searchTimeout) });
      if (shown.current !== on) return;
      const found = findCreated(spaces, unknown);
      setUnknown(undefined);
      if (found) setMade(found);
      else setFailure(t("It is not on {name}. You can create it again.", { name: locationName(server!) }));
    });

  const close = () => {
    // Closing would drop the answer to a request already sent.
    if (!pending.current) onClose();
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) close();
      }}
      title={t("New workspace on another computer")}
      about={t("It is created and kept on the computer you choose.")}
      width="sm"
      actions={
        <>
          <Button onClick={close}>{made || unknown ? t("Close") : t("Cancel")}</Button>
          {made ? (
            <Button kind="primary" onClick={() => open(made)}>
              {t("Open workspace")}
            </Button>
          ) : unknown ? (
            <Button kind="primary" busy={busy} disabled={phase !== "ready"} onClick={() => void look()}>
              {t("Check again")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              disabled={phase !== "ready"}
              why={phase === "ready" && !name.trim() && t("Give it a name first")}
              onClick={() => void create()}
            >
              {t("Create")}
            </Button>
          )}
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <Field label={t("Computer")}>
          <Select
            value={server?.id}
            onChange={(id) => {
              pick(id);
              setFailure(undefined);
            }}
            placeholder={t("Choose a computer")}
            options={others.map((s) => ({ value: s.id, label: locationName(s) }))}
            disabled={busy || Boolean(made || unknown)}
          />
        </Field>
        {server && phase === "loading" && (
          <p role="status">{t("Connecting to {name}", { name: locationName(server) })}</p>
        )}
        {server && phase === "unavailable" && (
          <div className="flex flex-wrap items-center gap-2">
            <p role="alert">
              {t("{name} cannot be reached. Check that it is on and connected.", {
                name: locationName(server),
              })}
            </p>
            <Button size="sm" onClick={retry}>
              {t("Try again")}
            </Button>
          </div>
        )}
        {server && phase === "denied" && (
          <p role="alert">
            {t("This device may not create workspaces on {name}. Ask its owner.", {
              name: locationName(server),
            })}
          </p>
        )}
        {server && !made && (phase === "ready" || unknown) && (
          <WorkspaceFields
            name={name}
            setName={setName}
            kind={kind}
            setKind={setKind}
            disabled={busy || Boolean(unknown)}
          />
        )}
        {server && unknown && (
          <p role="alert">
            {t("The connection dropped. “{workspace}” may already be on {name}.", {
              workspace: unknown.name,
              name: locationName(server),
            })}
          </p>
        )}
        {server && made && (
          <p role="status">
            {t("“{workspace}” is on {name}.", { workspace: made.name, name: locationName(server) })}
          </p>
        )}
        {failure && <p role="alert">{failure}</p>}
      </form>
    </Dialog>
  );
}
