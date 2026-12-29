import { engineFetch } from "@/engine/network";
import { useEffect, useState, type RefObject } from "react";
import type { Asset } from "@/contracts";
import { asError, useAction, useCall, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Waiting, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { linkedAsset } from "./asset-link";
import { rightsHi } from "./rights-hi";
import { Thumb, TOPICS } from "./common";

/** A short-lived link is fetched directly from the same engine. Keep it out of history and query storage. */
export function useAssetFile() {
  const call = useCall();
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  return async (id: string, download: boolean, signal?: AbortSignal) => {
    const link = await call("content.asset_link", { id, minutes: 2, download }, signal);
    if (linkedAsset(link.url, workspace) !== id) throw new Error(t("Could not open the file"));
    const result = await engineFetch(server.url, link.url, {
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      referrerPolicy: "no-referrer",
      signal,
    });
    if (!result.ok) throw new Error(t("Could not open the file"));
    return result.blob();
  };
}
export function Download({ id, name, label }: { id: string; name?: string; label?: string }) {
  const file = useAssetFile();
  const call = useCall();
  const [busy, set] = useState(false);
  const can = useCan();
  if (!can("content.asset_link")) return null;
  const save = async () => {
    set(true);
    try {
      const filename = name ?? (await call("content.asset_get", { id })).asset.name;
      const url = URL.createObjectURL(await file(id, true));
      const a = Object.assign(document.createElement("a"), { href: url, download: filename });
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 10000);
    } catch (e) {
      toast({ title: asError(e).message, tone: "trouble" });
    } finally {
      set(false);
    }
  };
  return (
    <Button size="sm" busy={busy} onClick={() => void save()}>
      {label ?? t("Download")}
    </Button>
  );
}
export function Player({
  asset,
  onReady,
  onRetry,
  videoRef,
  linked = false,
}: {
  asset: Asset;
  onReady?: () => void;
  onRetry?: () => void;
  videoRef?: RefObject<HTMLVideoElement | null>;
  /** The comparison transport coordinates both videos. */
  linked?: boolean;
}) {
  const [url, set] = useState("");
  const [failure, fail] = useState<unknown>();
  const file = useAssetFile();
  const [read] = useState(() => file);
  useEffect(() => {
    const ctl = new AbortController();
    let src = "";
    read(asset.id, false, ctl.signal).then(
      (blob) => {
        if (!ctl.signal.aborted) {
          src = URL.createObjectURL(blob);
          set(src);
        }
      },
      (e) => {
        if (!ctl.signal.aborted) fail(e);
      },
    );
    return () => {
      ctl.abort();
      if (src) URL.revokeObjectURL(src);
    };
  }, [asset.id, read]);
  const failed = () => fail(new Error(t("Could not open the file")));
  if (failure && (onRetry || !url || asset.kind === "image"))
    return <ErrorNote error={asError(failure)} onRetry={onRetry} />;
  if (!url) return <Waiting />;
  if (asset.kind === "audio" || asset.kind === "video")
    return (
      <>
        {asset.kind === "audio" ? (
          // Original media may not include captions. Never generate a transcript without consent.
          // oxlint-disable-next-line jsx-a11y/media-has-caption
          <audio className="w-full" controls src={url} onLoadedData={onReady} onError={failed} />
        ) : (
          // oxlint-disable-next-line jsx-a11y/media-has-caption
          <video
            ref={videoRef}
            className="max-h-[48vh] w-full"
            controls={!linked}
            aria-label={asset.name}
            disablePictureInPicture={linked}
            playsInline
            src={url}
            onLoadedData={onReady}
            onError={failed}
          />
        )}
        {failure != null && <ErrorNote error={asError(failure)} />}
      </>
    );
  return (
    <img
      src={url}
      alt={asset.name}
      className="max-h-[48vh] w-full object-contain"
      onLoad={onReady}
      onError={failed}
    />
  );
}
export function AssetActions({ asset }: { asset: Asset }) {
  const [open, show] = useState(false);
  const can = useCan();
  const restore = useAction("content.asset_restore");
  if (asset.state === "archived")
    return can("content.asset_restore") ? (
      <Button size="sm" busy={restore.isPending} onClick={() => restore.mutate({ id: asset.id })}>
        {t("Restore")}
      </Button>
    ) : null;
  return (
    <>
      <Button
        size="sm"
        kind="ghost"
        aria-label={t("Open {name}", { name: asset.name })}
        onClick={() => show(true)}
      >
        {t("Open")}
      </Button>
      {open && <Details asset={asset} close={() => show(false)} />}
    </>
  );
}
function Details({ asset: a, close }: { asset: Asset; close: () => void }) {
  const can = useCan();
  const [original] = useState(a);
  const [name, rename] = useState(a.name);
  const [tags, tag] = useState(a.tags.join(", "));
  const [rights, change] = useState(a.rights);
  const edit = can("content.asset_update");
  const detail = useOp(
    "content.asset_get",
    { id: a.id },
    { topics: TOPICS, enabled: can("content.asset_get") },
  );
  const used = detail.data?.used_in ?? [];
  const problems = detail.data?.problems ?? [];
  const dirty = original.name !== name || tags !== original.tags.join(", ") || rights !== original.rights;
  // Analysis can update dimensions and duration while the form is open.
  // Only block a save when the fields it would replace have changed.
  const stale = [a, detail.data?.asset].some(
    (item) =>
      item &&
      (item.state !== original.state ||
        (original.name !== name && item.name !== original.name) ||
        (tags !== original.tags.join(", ") && JSON.stringify(item.tags) !== JSON.stringify(original.tags)) ||
        (rights !== original.rights && JSON.stringify(item.rights) !== JSON.stringify(original.rights))),
  );
  const update = useAction("content.asset_update", { quiet: true, onSuccess: close });
  const archive = useAction("content.asset_archive", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      title={a.name}
      onOpenChange={(o) => !o && close()}
      actions={
        <>
          {can("content.asset_archive") && (
            <Button kind="ghost" busy={archive.isPending} onClick={() => archive.mutate({ id: a.id })}>
              {t("Archive")}
            </Button>
          )}
          <Download id={a.id} name={a.name} />
          {edit && (
            <Button
              kind="primary"
              busy={update.isPending}
              why={
                stale ? t("This file changed. Reopen it before saving.") : !name.trim() && t("Give it a name")
              }
              onClick={() =>
                update.mutate({
                  id: a.id,
                  name: original.name !== name ? name.trim() : undefined,
                  tags:
                    tags !== original.tags.join(", ")
                      ? tags
                          .split(",")
                          .map((x) => x.trim())
                          .filter(Boolean)
                      : undefined,
                  rights: rights !== original.rights ? rights : undefined,
                })
              }
            >
              {t("Save")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {can("content.asset_link") && ["audio", "image", "video"].includes(a.kind) ? (
          <Player asset={a} />
        ) : (
          <Thumb asset={a} whole />
        )}
        <Field label={t("Name")}>
          <Input readOnly={!edit} value={name} onChange={(e) => rename(e.target.value)} />
        </Field>
        <Field label={t("Tags separated by commas")}>
          <Input readOnly={!edit} value={tags} onChange={(e) => tag(e.target.value)} />
        </Field>
        {can("content.project_get") && used.length > 0 && (
          <details>
            <summary className="cursor-pointer">
              {t("Projects using this file ({n})", { n: used.length })}
            </summary>
            <ul className="max-h-48 overflow-auto">
              {used.map((item) => (
                <li key={item.project_id}>
                  <Button
                    size="sm"
                    kind="ghost"
                    why={dirty && t("Save your changes before opening a project.")}
                    onClick={() => {
                      close();
                      go("/content/projects/" + item.project_id);
                    }}
                  >
                    <span className="truncate">{item.title}</span>
                  </Button>
                </li>
              ))}
            </ul>
          </details>
        )}
        {detail.error && <ErrorNote error={detail.error} onRetry={() => void detail.refetch()} />}
        <details>
          <summary className="cursor-pointer">{t("Usage rights")}</summary>
          {problems.length > 0 && (
            <ul className="my-2 space-y-1 text-sm text-fg2">
              {problems.map((item) => (
                <li key={item.message}>{language() === "hi" ? rightsHi(item.message) : item.message}</li>
              ))}
            </ul>
          )}
          {(["owner", "licence", "attribution", "notes"] as const).map((k) => (
            <Field
              key={k}
              label={
                {
                  owner: t("Rights holder"),
                  licence: t("Licence"),
                  attribution: t("Credit line"),
                  notes: t("Notes"),
                }[k]
              }
            >
              <Input
                readOnly={!edit}
                value={rights[k] ?? ""}
                onChange={(e) => change({ ...rights, [k]: e.target.value || null })}
              />
            </Field>
          ))}
        </details>
        {update.error && <ErrorNote error={update.error} />}
        {archive.error && <ErrorNote error={archive.error} />}
      </div>
    </Dialog>
  );
}
