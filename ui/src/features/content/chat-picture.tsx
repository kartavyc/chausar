/** Move the reviewed attachment into the same workspace, with a separate choice
 * and price check for generation. Opening or cancelling a preview never imports. */
import { ImagePlus, Users, Lock, SlidersHorizontal, Sparkles } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import type { File, GenerationProvider } from "@/contracts";
import { type FilePart, useOp, useHas, useCall, useWorkspace, type EngineError, asError } from "@/engine";
import { useFileUrl } from "@/engine/files";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Select, Waiting, bytes, cx } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";

const Variation = lazy(() => import("./generate").then((m) => ({ default: m.Form })));

export function usePictureEdit(file: FilePart, current: File | undefined, close: () => void) {
  const [review, set] = useState(false);
  const owner = useOwner();
  const can = useCan();
  const copy = useHas("content.picture_copy");
  const version = file.version;
  if (
    !copy ||
    !owner ||
    !can("content.picture_copy") ||
    !can("content.image_edit") ||
    !current ||
    current.draft ||
    current.withheld != null ||
    current.missing?.length ||
    !version ||
    !/^image\/(png|jpeg|webp)$/i.test(file.mime)
  )
    return {};
  return {
    button: (
      <Button kind="primary" size="sm" icon={ImagePlus} onClick={() => set(true)}>
        {t("Edit in Content")}
      </Button>
    ),
    review: review && (
      <Review
        key={JSON.stringify([file.file_id, version])}
        id={file.file_id}
        name={file.name}
        version={version}
        back={() => set(false)}
        close={close}
      />
    ),
  };
}

function edits(p: GenerationProvider) {
  return p.kinds.includes("image") && !!p.connector && p.options.some((o) => o.kind === "image");
}

function Review({
  id,
  name,
  version,
  back,
  close,
}: {
  id: string;
  name: string;
  version: number;
  back: () => void;
  close: () => void;
}) {
  const ws = useWorkspace();
  const can = useCan();
  const call = useCall();
  const who = useOp("people.audiences", {}, { topics: ["devices", "workspaces"] });
  const all = useOp("workspaces.list", {}, { topics: ["workspaces"] });
  const versions = useOp("files.versions", { id }, { topics: ["files"] });
  const providers = useOp(
    "content.providers",
    {},
    { topics: ["connections"], enabled: can("content.generate") },
  );
  const { url, error: invalid } = useFileUrl(id, version);
  const [loaded, load] = useState<"ready" | "bad">();
  const [choice, choose] = useState("local");
  const [account, pick] = useState("");
  const [error, fail] = useState<EngineError>();
  const [saved, save] = useState(false);
  const [variation, open] = useState<{ asset: string; provider: string }>();
  const [busy, pending] = useState(false);
  const job = useRef<AbortController | null>(null);
  useEffect(() => () => job.current?.abort(), []);
  const access = who.data?.find((a) => a.workspace_id === ws.id);
  const shared = !!(access?.other_devices || access?.pending_invite);
  const entry = versions.data?.find((v) => v.version === version);
  const issue = who.error ?? versions.error;
  const ai = choice === "ai";
  const services = providers.error ? [] : (providers.data ?? []).filter(edits);
  const choices = services.filter((p) => p.connected);
  const provider = choices.find((p) => p.id === account) ?? (!account ? choices[0] : undefined);
  const blocked =
    invalid || loaded === "bad" || (!versions.isPending && !entry) || (!who.isPending && !access);
  const ready = loaded === "ready" && !!access && !!entry && !issue && !blocked && (!ai || !!provider);
  const uncertain = error?.code === "uncertain";
  const submit = async () => {
    if (!ready || !entry || job.current || uncertain) return;
    const ctl = new AbortController();
    job.current = ctl;
    pending(true);
    fail(undefined);
    try {
      const { asset } = await call(
        "content.picture_copy",
        { file_id: id, version, sha256: entry.sha256, library_workspace_id: ws.id, shared },
        ctl.signal,
      );
      if (ctl.signal.aborted) return;
      save(true);
      if (asset.sha256 !== entry.sha256 || asset.state !== "active") {
        load("bad");
        return;
      }
      if (ai && provider) open({ asset: asset.id, provider: provider.id });
      else {
        const result = await call(
          "content.image_edit",
          { asset_id: asset.id, title: asset.name, ops: [] },
          ctl.signal,
        );
        if (!ctl.signal.aborted) {
          close();
          go("/content/projects/" + result.project.id);
        }
      }
    } catch (e) {
      if (!ctl.signal.aborted) fail(asError(e));
    } finally {
      job.current = null;
      pending(false);
    }
  };
  if (variation)
    return (
      <Suspense fallback={<Waiting />}>
        <Variation initialPicture={variation.asset} initialProvider={variation.provider} onClose={close} />
      </Suspense>
    );
  return (
    <Dialog
      open
      title={t("Edit in Content")}
      width="lg"
      onOpenChange={(on) => {
        if (!on && !job.current) back();
      }}
      actions={
        <>
          <Button kind="ghost" disabled={busy} onClick={back}>
            {t("Back")}
          </Button>
          {uncertain ? (
            <Button
              onClick={() => {
                close();
                go("/content?view=projects");
              }}
            >
              {t("Check Projects")}
            </Button>
          ) : (
            <Button kind="primary" disabled={!ready} busy={busy} onClick={() => void submit()}>
              {ai ? t("Copy and prepare draft") : t("Copy and open editor")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-4 narrow:gap-3">
        {issue ? (
          <ErrorNote error={issue} />
        ) : blocked ? (
          <p role="alert">{t("This version is unavailable.")}</p>
        ) : (
          <>
            <figure className="overflow-hidden rounded-xl border border-line bg-wash">
              {url ? (
                <img
                  src={url}
                  alt={name}
                  onLoad={() => load("ready")}
                  onError={() => load("bad")}
                  className="mx-auto max-h-[28vh] w-full object-contain narrow:max-h-[17vh]"
                />
              ) : (
                <Waiting rows={2} />
              )}
              <figcaption className="flex flex-wrap items-center justify-between gap-1 bg-surface px-3 py-2 text-sm">
                <span className="min-w-0 flex-1 truncate font-medium">{name}</span>
                <span className="text-mute">
                  {t("Sent version {n}", { n: version })}
                  {entry && " · " + bytes(entry.size)}
                </span>
              </figcaption>
            </figure>
            {access && (
              <div className="flex items-start gap-2 text-sm text-fg2">
                {shared ? (
                  <Users aria-hidden size={16} className="mt-0.5 shrink-0" />
                ) : (
                  <Lock aria-hidden size={16} className="mt-0.5 shrink-0" />
                )}
                <div>
                  <p className="font-medium text-fg">
                    {shared
                      ? t("Shared library in {name}", { name: workspaceName(ws, all.data) })
                      : t("Owner devices only in {name}", { name: workspaceName(ws, all.data) })}
                  </p>
                  <p>
                    {t(
                      "Everyone with access to this workspace can open the library copy, including future members. It stays if you delete the chat.",
                    )}
                  </p>
                </div>
              </div>
            )}

            <div className="grid gap-2 sm:grid-cols-2">
              {(["local", "ai"] as const).map((mode) => {
                const local = mode === "local";
                const Icon = local ? SlidersHorizontal : Sparkles;
                if (!local && !can("content.generate")) return null;
                return (
                  <button
                    key={mode}
                    type="button"
                    aria-pressed={choice === mode}
                    disabled={busy}
                    onClick={() => choose(mode)}
                    className={cx(
                      "rounded-xl border p-3 text-left hover:bg-hover",
                      choice === mode ? "border-accent-strong bg-accent-soft" : "border-line",
                    )}
                  >
                    <span className="flex items-center gap-2 font-medium">
                      <Icon aria-hidden size={17} />
                      {local ? t("Photo editor") : t("AI variation")}
                    </span>
                    <span className="mt-1 block text-sm text-fg2">
                      {local
                        ? t("Crop, adjust colours and add text without an AI provider.")
                        : t("Start with this picture. Review the price before sending anything.")}
                    </span>
                  </button>
                );
              })}
            </div>
            {ai &&
              (providers.error ? (
                <ErrorNote error={providers.error} />
              ) : providers.isPending ? (
                <Waiting rows={1} />
              ) : choices.length ? (
                <Field label={t("Made by")}>
                  <Select
                    disabled={busy}
                    value={provider?.id ?? ""}
                    onChange={pick}
                    options={choices.map((p) => ({ value: p.id, label: said(p.title) }))}
                  />
                </Field>
              ) : (
                <div className="space-y-2 text-sm">
                  <p>{t("Connect an image provider to make variations. Your photo stays here.")}</p>
                  <div className="flex flex-wrap gap-2">
                    {services.map((p) => (
                      <Button
                        disabled={busy}
                        key={p.id}
                        size="sm"
                        onClick={() => {
                          close();
                          openPanel("connector", p.connector!);
                        }}
                      >
                        {said(p.title)}
                      </Button>
                    ))}
                  </div>
                </div>
              ))}
          </>
        )}
        {error && <ErrorNote error={error} />}
        {error && saved && <p role="status">{t("Your picture is already in the Content library.")}</p>}
      </div>
    </Dialog>
  );
}
