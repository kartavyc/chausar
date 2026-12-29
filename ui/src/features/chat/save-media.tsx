import { useLayoutEffect, useRef, useState } from "react";
import { type FilePart, type Message, asError, useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, toastError } from "@/kit";
import { useOwner } from "@/shell/role";
import { SavedLink } from "./web-link";

// files.read verifies the digest of the requested revision, up to 16 MiB.
// asset_import by file_id would silently take the latest revision instead.
export function pinnedMedia(file: FilePart) {
  return (
    file.version != null &&
    Number.isSafeInteger(file.version) &&
    file.version > 0 &&
    !!file.sha256 &&
    /^[0-9a-f]{64}$/.test(file.sha256) &&
    file.size > 0 &&
    file.size <= 16 * 1024 * 1024 &&
    /^(image\/(png|jpeg|webp|gif)|video\/(mp4|webm))$/.test(file.mime)
  );
}

export function sameAttachment(shown: Message, current: Message, part: number, file: FilePart) {
  const item = current.parts[part];
  return (
    current.state === "complete" &&
    current.id === shown.id &&
    current.workspace_id === shown.workspace_id &&
    current.conversation_id === shown.conversation_id &&
    current.updated_at === shown.updated_at &&
    current.sender.kind === "agent" &&
    shown.sender.kind === "agent" &&
    current.sender.agent_id === shown.sender.agent_id &&
    item?.type === "file" &&
    item.file_id === file.file_id &&
    item.version === file.version &&
    item.sha256 === file.sha256 &&
    item.name === file.name &&
    item.mime === file.mime &&
    item.size === file.size
  );
}

type Source = { message: Message; part: number; file: FilePart };
export function SaveMedia(source: Source) {
  const owner = useOwner();
  const workspace = useWorkspace();
  const supported = useHasAll(["messages.get", "files.read", "content.asset_import", "content.asset_get"]);
  const { message, file, part } = source;
  if (
    !owner ||
    !supported ||
    workspace.id !== message.workspace_id ||
    workspace.state !== "active" ||
    !pinnedMedia(file) ||
    !sameAttachment(message, message, part, file)
  )
    return null;
  return (
    <Save
      key={JSON.stringify([
        workspace.id,
        message.id,
        message.updated_at,
        part,
        file.file_id,
        file.version,
        file.sha256,
      ])}
      {...source}
    />
  );
}

function Save({ message, file, part }: Source) {
  const call = useCall();
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<string>();
  const [changed, setChanged] = useState(false);
  const active = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => active.current?.abort(), []);
  async function save() {
    if (active.current) return;
    const attempt = new AbortController();
    active.current = attempt;
    const { signal } = attempt;
    setBusy(true);
    try {
      const { file: revision, base64 } = await call(
        "files.read",
        { id: file.file_id, version: file.version, encoding: "base64" },
        signal,
      );
      if (
        !base64 ||
        revision.workspace_id !== message.workspace_id ||
        revision.id !== file.file_id ||
        revision.version !== file.version ||
        revision.sha256 !== file.sha256 ||
        revision.mime !== file.mime ||
        revision.size !== file.size ||
        revision.state !== "live" ||
        revision.draft ||
        revision.withheld
      )
        return setChanged(true);
      const current = await call("messages.get", { id: message.id }, signal);
      if (!sameAttachment(message, current, part, file)) return setChanged(true);
      signal.throwIfAborted();
      const { asset } = await call("content.asset_import", { name: file.name, base64, tags: [] }, signal);
      if (asset.sha256 !== file.sha256) return setChanged(true);
      setSaved(asset.id);
    } catch (error) {
      if (!signal.aborted) toastError(asError(error));
    } finally {
      active.current = null;
      setBusy(false);
    }
  }
  if (changed)
    return (
      <p className="text-sm text-fg2" role="alert">
        {t("Check the original message and file before saving this version.")}
      </p>
    );
  if (saved)
    return (
      <div className="text-sm text-fg2" role="status">
        {t("Saved in Content")} · <SavedLink id={saved} />
      </div>
    );
  return (
    <Button
      size="sm"
      kind="ghost"
      busy={busy}
      onClick={() => void save()}
      aria-label={t("Save {name} in Content", { name: file.name })}
    >
      {t("Save in Content")}
    </Button>
  );
}
