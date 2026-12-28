import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  asError,
  type FilePart,
  type Input,
  type Output,
  opQuery,
  useCall,
  useEngine,
  useFiles,
  useWorkspace,
} from "@/engine";
import { cleanText } from "@/features/agents/names";
import { FilePreview } from "@/features/chat/file-preview";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, toastError } from "@/kit";
import { ViewBody, readView } from "@/kit/view";
import { TablePreview } from "./table";

export type AgentArtifact = Output<"files.agent_results">["items"][number];
type SavedFile = Extract<AgentArtifact["target"], { kind: "file" }>;
type ResultRequest = Input<"files.agent_result">;
type ResultFilePreview = Extract<Output<"files.agent_result">, { kind: "file" }>["preview"];

const unavailable = () => <p role="alert">{t("This result is no longer available.")}</p>;
const accessLost = (code: string) => ["not_found", "denied", "unauthorized", "auth_required"].includes(code);

export function ArtifactPreview({
  item,
  close,
  sourceLink,
  topics,
}: {
  item: AgentArtifact;
  close: () => void;
  sourceLink?: ReactNode;
  topics: string[];
}) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const input: ResultRequest = useMemo(() => {
    const { conversation_id, message_id, agent_id, key, name, target } = item;
    return { conversation_id, message_id, agent_id, key, name, target };
  }, [item]);
  const query = useQuery({
    ...opQuery(engine, workspace, "files.agent_result", input, topics),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const error = query.error && asError(query.error);
  const { target } = item;
  const name = cleanText(item.name) || t("Untitled result");
  const result = !query.isFetching && !error ? query.data : undefined;
  const preview =
    target.kind === "file" && result?.kind === "file" && exactFile(result.preview, target, workspace)
      ? result.preview
      : undefined;
  const view = result?.kind === "visual" && result.view.type === target.kind ? readView(result.view) : null;
  return (
    <Dialog
      open
      title={name}
      width="lg"
      about={target.kind === "file" ? t("Version {n}", { n: target.version }) : undefined}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      actions={preview || view ? sourceLink : undefined}
    >
      {query.isFetching || query.isPending ? (
        <Waiting />
      ) : error && !accessLost(error.code) ? (
        <ErrorNote error={error} onRetry={() => void query.refetch()} />
      ) : preview && target.kind === "file" ? (
        <SavedFilePreview key={preview.url} input={input} target={target} preview={preview} close={close} />
      ) : view ? (
        <ViewBody view={view} explore={{ expanded: true, title: name }} />
      ) : (
        unavailable()
      )}
    </Dialog>
  );
}

function exactFile(preview: ResultFilePreview, target: SavedFile, workspace: string) {
  const file = preview.file;
  return (
    !!preview.url &&
    file.workspace_id === workspace &&
    file.id === target.id &&
    file.state === "live" &&
    !file.draft &&
    !file.withheld &&
    !file.missing?.length &&
    file.version === target.version &&
    file.sha256 === target.sha256
  );
}

function SavedFilePreview({
  input,
  target,
  preview,
  close,
}: {
  input: ResultRequest;
  target: SavedFile;
  preview: ResultFilePreview;
  close: () => void;
}) {
  const files = useFiles();
  const call = useCall();
  const workspace = useWorkspace().id;
  const transfer = useRef<AbortController>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => () => transfer.current?.abort(), []);
  const readPage = useCallback(
    async (page: number, signal: AbortSignal) => {
      const result = await call("files.agent_result", { ...input, pdf_page: page }, signal);
      if (result.kind !== "file" || !exactFile(result.preview, target, workspace))
        throw new Error("Result revision changed");
      return result.preview;
    },
    [call, input, target, workspace],
  );
  const file: FilePart = useMemo(
    () => ({
      type: "file",
      file_id: target.id,
      version: target.version,
      name: input.name,
      mime: target.mime,
      size: target.size,
      sha256: target.sha256,
    }),
    [input.name, target],
  );
  async function save() {
    if (transfer.current) return;
    const request = new AbortController();
    transfer.current = request;
    setSaving(true);
    try {
      await files.saveLink(preview.url, input.name, request.signal);
    } catch (error) {
      if (!request.signal.aborted) {
        const issue = asError(error);
        if (accessLost(issue.code)) close();
        toastError(issue);
      }
    } finally {
      transfer.current = null;
      if (!request.signal.aborted) setSaving(false);
    }
  }
  return (
    <>
      {preview.kind === "table" && preview.rows?.length ? (
        <TablePreview p={preview} savedRevision />
      ) : (
        <FilePreview file={file} preview={preview} result={{ mediaLink: preview.url, readPage }} />
      )}
      {preview.kind !== "pdf" && preview.truncated && (
        <p className="my-2 text-sm text-mute">{t("Only the start is shown.")}</p>
      )}
      <Button size="sm" className="mt-3" busy={saving} onClick={() => void save()}>
        {t("Download this version")}
      </Button>
    </>
  );
}
