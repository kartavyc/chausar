import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { Agent, Asset, Generation } from "@/contracts";
import { asError, EngineError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { CropPicture } from "@/features/agents/portrait";
import { portraitPreview } from "@/features/agents/portrait-pixels";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Select, Waiting } from "@/kit";
import { useAgentAccess, useOwner } from "@/shell/role";

const operations = [
  "content.asset_get",
  "content.generation_get",
  "content.thumbnail",
  "agents.list",
  "agents.get",
  "agents.set_portrait",
] as const;

function isPicture(asset: Asset) {
  return asset.state === "active" && asset.kind === "image" && /^image\/(png|jpeg|webp)$/.test(asset.mime);
}

export function generatedPicture(asset: Asset, generation?: Generation) {
  return (
    isPicture(asset) &&
    generation?.id === asset.provenance.generation_id &&
    generation?.kind === "image" &&
    generation.state === "done" &&
    generation.asset_ids.includes(asset.id)
  );
}

function samePicture(shown: Asset, current: Asset) {
  return (
    isPicture(current) &&
    current.id === shown.id &&
    current.sha256 === shown.sha256 &&
    !!shown.meta.thumb &&
    current.meta.thumb === shown.meta.thumb &&
    current.provenance.generation_id === shown.provenance.generation_id
  );
}

export function ChatAssetPortrait({ asset }: { asset: Asset }) {
  const workspace = useWorkspace();
  const owner = useOwner();
  const supported = useHasAll(operations);
  const generation = asset.provenance.generation_id;
  const allowed = owner === true && supported && workspace.state === "active" && isPicture(asset);
  const made = useOp(
    "content.generation_get",
    { id: generation ?? "" },
    { enabled: allowed && !!generation, topics: ["content_generations"] },
  );
  if (!allowed || made.error || !generatedPicture(asset, made.data)) return null;
  return (
    <PortraitAction
      key={JSON.stringify([workspace.id, asset.id, asset.sha256, asset.meta.thumb, generation])}
      asset={asset}
      workspace={workspace.id}
    />
  );
}

function PortraitAction({ asset, workspace }: { asset: Asset; workspace: string }) {
  const button = useRef<HTMLButtonElement>(null);
  const [open, show] = useState(false);
  return (
    <>
      <Button
        ref={button}
        size="sm"
        aria-haspopup="dialog"
        why={!asset.meta.thumb && t("A picture preview is needed to crop a portrait.")}
        onClick={() => show(true)}
      >
        {t("Use as agent portrait")}
      </Button>
      {open && (
        <PortraitReview asset={asset} workspace={workspace} returnTo={button} close={() => show(false)} />
      )}
    </>
  );
}

type Choice = { id: string; previous: string; bitmap: ImageBitmap };

function PortraitReview({
  asset,
  workspace,
  returnTo,
  close,
}: {
  asset: Asset;
  workspace: string;
  returnTo: RefObject<HTMLButtonElement | null>;
  close: () => void;
}) {
  const call = useCall();
  const access = useAgentAccess();
  const agents = useOp("agents.list", {});
  const [id, choose] = useState("");
  const [choice, review] = useState<Choice>();
  const [busy, loading] = useState(false);
  const [error, fail] = useState<EngineError>();
  const reading = useRef<AbortController>(undefined);
  const advanced = useRef(false);
  const eligible = (a: Agent) =>
    a.workspace_id === workspace && a.state !== "archived" && !a.hidden && access([a.id], "manage");
  const options = agents.error ? [] : (agents.data ?? []).filter(eligible);
  const selected = options.find((a) => a.id === id);
  useLayoutEffect(() => () => reading.current?.abort(), [call]);
  useLayoutEffect(() => () => choice?.bitmap.close(), [choice]);

  async function check(target: { id: string; previous: string }, signal: AbortSignal) {
    // The library item is immutable, but its availability and the agent's
    // portrait can change while the picker or crop is open.
    const [{ asset: current }, agent] = await Promise.all([
      call("content.asset_get", { id: asset.id }, signal),
      call("agents.get", { id: target.id }, signal),
    ]);
    signal.throwIfAborted();
    if (!samePicture(asset, current))
      throw new EngineError({ code: "conflict", message: t("This Content picture is no longer available.") });
    if (agent.id !== target.id || !eligible(agent) || (agent.portrait ?? "") !== target.previous)
      throw new EngineError({
        code: "conflict",
        message: t("The agent or portrait changed. Choose the agent again."),
      });
  }

  async function load() {
    if (!selected || reading.current) return;
    const target = { id: selected.id, previous: selected.portrait ?? "" };
    const attempt = new AbortController();
    reading.current = attempt;
    loading(true);
    fail(undefined);
    try {
      await check(target, attempt.signal);
      const preview = await call("content.thumbnail", { id: asset.id }, attempt.signal);
      attempt.signal.throwIfAborted();
      const bitmap = await portraitPreview(preview);
      if (attempt.signal.aborted) {
        bitmap?.close();
        return;
      }
      if (!bitmap) {
        fail(
          new EngineError({ code: "invalid_input", message: t("This picture preview could not be opened.") }),
        );
        return;
      }
      advanced.current = true;
      review({ ...target, bitmap });
    } catch (issue) {
      if (!attempt.signal.aborted) fail(asError(issue));
    } finally {
      if (reading.current === attempt) reading.current = undefined;
      if (!attempt.signal.aborted) loading(false);
    }
  }

  if (choice && selected?.id === choice.id)
    return (
      <CropPicture
        a={selected}
        previous={choice.previous}
        bitmap={choice.bitmap}
        close={close}
        beforeSave={(signal) => check(choice, signal)}
        returnTo={returnTo}
      />
    );

  return (
    <Dialog
      open
      title={t("Use as agent portrait")}
      about={t("Choose an agent in this workspace to crop the Content picture preview for their portrait.")}
      returnTo={returnTo}
      onCloseAutoFocus={(event) => {
        if (!advanced.current) return;
        event.preventDefault();
        advanced.current = false;
      }}
      onOpenChange={(visible) => !visible && close()}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" disabled={!selected || !!choice} busy={busy} onClick={() => void load()}>
            {t("Review crop")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        {agents.error ? (
          <ErrorNote error={agents.error} />
        ) : choice ? (
          <p role="alert">{t("The agent or portrait changed. Choose the agent again.")}</p>
        ) : agents.isPending ? (
          <Waiting rows={1} />
        ) : options.length ? (
          <Field label={t("Choose an agent")}>
            <Select
              value={selected?.id}
              onChange={(next) => {
                choose(next);
                fail(undefined);
              }}
              disabled={busy}
              options={options.map((a) => ({ value: a.id, label: agentName(a, { always: true }) }))}
            />
          </Field>
        ) : (
          <p role="status">{t("No agents are available in this workspace.")}</p>
        )}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
