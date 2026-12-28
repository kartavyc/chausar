import { useQuery } from "@tanstack/react-query";
import { type ReactNode } from "react";
import { asError, type Message, type Output, opQuery, useEngine, useFiles, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { FilePreview } from "@/features/chat/file-preview";
import { readOutput } from "@/features/chat/outside";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, toastError } from "@/kit";
import { ViewBody, readView } from "@/kit/view";
import { TablePreview } from "./table";

export type AgentArtifact = Output<"files.agent_results">["items"][number];
type SavedFile = Extract<AgentArtifact["target"], { kind: "file" }>;

const unavailable = () => <p role="alert">{t("This result is no longer available.")}</p>;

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
  const source = useQuery({
    ...opQuery(engine, workspace, "messages.get", { id: item.message_id }, topics),
    refetchOnMount: "always",
  });
  const message = source.data;
  const current =
    !source.error &&
    !source.isFetching &&
    message?.state === "complete" &&
    message.workspace_id === workspace &&
    message.id === item.message_id &&
    message.conversation_id === item.conversation_id &&
    message.sender.kind === "agent" &&
    message.sender.agent_id === item.agent_id;
  const { target } = item;
  const name = cleanText(item.name) || t("Untitled result");
  return (
    <Dialog
      open
      title={name}
      width="lg"
      about={target.kind === "file" ? t("Version {n}", { n: target.version }) : undefined}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      actions={current ? sourceLink : undefined}
    >
      {source.isFetching || source.isPending ? (
        <Waiting />
      ) : source.error ? (
        <ErrorNote error={source.error} onRetry={() => void source.refetch()} />
      ) : current ? (
        target.kind === "file" ? (
          stillInReply(message, item.name, target) ? (
            <SavedFilePreview name={item.name} target={target} topics={topics} />
          ) : (
            unavailable()
          )
        ) : (
          <ReplyResult message={message} target={target} name={name} />
        )
      ) : (
        unavailable()
      )}
    </Dialog>
  );
}

function stillInReply(message: Message, name: string, target: SavedFile): boolean {
  return message.parts.some((part) => {
    if (part.type === "file")
      return (
        part.file_id === target.id &&
        part.version === target.version &&
        part.sha256 === target.sha256 &&
        part.name === name
      );
    if (
      part.type !== "tool" ||
      part.state !== "done" ||
      !["files.write", "documents.make"].includes(part.name)
    )
      return false;
    const value = readOutput(part.output).pieces[0]?.value;
    if (!value || typeof value !== "object") return false;
    const receipt = value as { id?: unknown; version?: unknown; name?: unknown };
    // Tool observations in chat may mask hashes. The index checks the host's receipt and the
    // preview operation checks the revision digest before opening its bytes.
    return receipt.id === target.id && receipt.version === target.version && receipt.name === name;
  });
}

function ReplyResult({
  message,
  target,
  name,
}: {
  message: Message;
  target: Exclude<AgentArtifact["target"], SavedFile>;
  name: string;
}) {
  const part = message.parts[target.part];
  let spec = part?.type === "view" ? part.spec : undefined;
  for (const index of target.path)
    spec = spec?.type === "stack" || spec?.type === "row" ? spec.items[index] : undefined;
  const view = spec?.type === target.kind ? readView(spec) : null;
  return view ? <ViewBody view={view} explore={{ expanded: true, title: name }} /> : unavailable();
}

function SavedFilePreview({ name, target, topics }: { name: string; target: SavedFile; topics: string[] }) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const files = useFiles();
  const { id, version, sha256, mime, size } = target;
  const query = useQuery({
    ...opQuery(engine, workspace, "files.preview", { id, version, reviewed_sha256: sha256 }, topics),
    refetchOnMount: "always",
    gcTime: 0,
  });
  if (query.isFetching || query.isPending) return <Waiting />;
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  const preview = query.data;
  const current = preview?.file;
  if (
    !current ||
    current.workspace_id !== workspace ||
    current.id !== id ||
    current.state !== "live" ||
    current.draft ||
    current.withheld ||
    current.missing?.length ||
    current.version < version ||
    (current.version === version && current.sha256 !== sha256)
  )
    return unavailable();

  return (
    <>
      {preview.kind === "table" && preview.rows?.length ? (
        <TablePreview p={preview} savedRevision />
      ) : (
        <FilePreview
          file={{ type: "file", file_id: id, version, name, mime, size, sha256 }}
          preview={preview}
        />
      )}
      {preview.kind !== "pdf" && preview.truncated && (
        <p className="my-2 text-sm text-mute">{t("Only the start is shown.")}</p>
      )}
      <Button
        size="sm"
        className="mt-3"
        onClick={() => void files.save(id, name, version).catch((e) => toastError(asError(e)))}
      >
        {t("Download this version")}
      </Button>
    </>
  );
}
