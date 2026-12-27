import { useQuery } from "@tanstack/react-query";
import { ArrowUp, Folder, RefreshCw } from "lucide-react";
import { useState } from "react";
import type { Agent, File, LinkedFolder } from "@/contracts";
import { EngineError, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { FilePreview } from "@/features/chat/file-preview";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, IconButton, Section, List, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { agentRoot, childOf, sharedFolders, useFolderAction } from "./agent-scope";
import { FileRow } from "./entry-row";

function sameLink(a: LinkedFolder, b: LinkedFolder) {
  return a.path === b.path && a.disk_path === b.disk_path && a.created_at === b.created_at;
}

export function AgentFiles({ agent, dir }: { agent: Agent; dir: string }) {
  const [chosen, choose] = useState<LinkedFolder>();
  const canListLinks = useHas("files.linked") && !!agent.extra_dirs?.length;
  const links = useOp("files.linked", {}, { enabled: canListLinks });
  const shared = canListLinks && !links.error ? sharedFolders(agent, links.data ?? []) : [];
  const link = chosen && shared.find((l) => sameLink(l, chosen));
  return (
    <Section title={t("Agent files")}>
      <div className="flex flex-wrap gap-2">
        <Button
          aria-pressed={!chosen}
          icon={Folder}
          kind={!chosen ? "primary" : "plain"}
          onClick={() => choose(undefined)}
        >
          {t("Own folder")}
        </Button>
        {shared.map((l) => (
          <Button
            className="max-w-full"
            key={l.path}
            icon={Folder}
            aria-pressed={link === l}
            kind={link === l ? "primary" : "plain"}
            onClick={() => choose(l)}
          >
            <bdi className="truncate">{l.name}</bdi>
          </Button>
        ))}
      </div>
      <p className="my-3 text-sm text-fg2">
        {t("Shared folders appear here when the same folder is linked in Files and allowed in Details.")}
      </p>
      {canListLinks && links.error && <ErrorNote error={links.error} onRetry={() => void links.refetch()} />}
      {chosen && !link ? (
        <p role="alert">{t("This shared folder is no longer available. Choose another folder.")}</p>
      ) : (
        <Browse key={JSON.stringify([agent.id, dir, link])} id={agent.id} dir={dir} link={link} />
      )}
    </Section>
  );
}

function Browse({ id, dir, link }: { id: string; dir: string; link?: LinkedFolder }) {
  const root = link?.path ?? dir;
  const [folder, enter] = useState(root);
  const [file, open] = useState<File>();
  const ws = useWorkspace().id;
  const call = useCall();
  const preview = useHas("files.preview");
  // No query shared with Files. A linked name can be reused for a different
  // disk path. Check both grants around the read, including after a reconnect.
  const read = useQuery({
    queryKey: ["agent-files", ws, id, dir, link, folder, file?.id, file?.version],
    meta: { topics: ["files", "agents"] },
    gcTime: 0,
    retry: false,
    queryFn: async ({ signal }) => {
      const changed = () =>
        new EngineError({
          code: "conflict",
          message: t("The file or its access changed. Return to the folder and check again."),
        });
      async function verify() {
        const agent = await call("agents.get", { id }, signal);
        if (agentRoot(agent, id, ws) !== dir) throw changed();
        if (link) {
          const all = await call("files.linked", {}, signal);
          if (!sharedFolders(agent, all).some((l) => sameLink(l, link))) throw changed();
        }
      }
      await verify();
      if (file) {
        const p = await call("files.preview", { path: file.path }, signal);
        if (
          p.file.workspace_id !== ws ||
          p.file.id !== file.id ||
          p.file.state !== "live" ||
          p.file.path !== file.path ||
          p.file.version !== file.version ||
          p.file.sha256 !== file.sha256
        )
          throw changed();
        await verify();
        return { preview: p };
      }
      const entries = await call("files.list", { path: folder }, signal);
      if (link) await verify();
      return { entries: entries.filter((e) => childOf(e, folder, ws)) };
    },
  });
  return (
    <>
      <div className="flex items-center gap-2 border-b border-line py-2">
        {(file || folder !== root) && (
          <IconButton
            icon={ArrowUp}
            label={t("Back to folder")}
            onClick={() => (file ? open(undefined) : enter(folder.slice(0, folder.lastIndexOf("/"))))}
          />
        )}
        <bdi className="min-w-0 flex-1 wrap-anywhere text-sm">{file?.path ?? folder}</bdi>
        <IconButton
          icon={RefreshCw}
          label={t("Refresh")}
          disabled={read.isFetching}
          onClick={() => void read.refetch()}
        />
      </div>
      {read.isFetching ? (
        <Waiting />
      ) : read.error ? (
        <div className="py-3">
          <ErrorNote error={read.error} onRetry={() => void read.refetch()} />
          {!link &&
            !file &&
            folder === dir &&
            read.error instanceof EngineError &&
            read.error.code === "not_found" && (
              <CreateFolder id={id} dir={dir} done={() => void read.refetch()} />
            )}
        </div>
      ) : read.data?.preview && file && preview ? (
        <div className="pt-4">
          <FilePreview
            key={file.id}
            preview={read.data.preview}
            file={{ ...file, type: "file", file_id: file.id }}
          />
          {read.data.preview.truncated && (
            <p className="text-sm text-mute">{t("Only the start is shown.")}</p>
          )}
        </div>
      ) : read.data?.entries?.length ? (
        <List>
          {read.data.entries.map((e) => (
            <FileRow
              key={e.path}
              e={e}
              go={
                e.kind === "folder"
                  ? () => enter(e.path)
                  : preview && e.file
                    ? () => open(e.file!)
                    : undefined
              }
            />
          ))}
        </List>
      ) : (
        <Empty title={t("This folder is empty")} />
      )}
    </>
  );
}

export function CreateFolder({
  id,
  dir,
  chat,
  done,
}: {
  id: string;
  dir: string;
  chat?: string;
  done: () => void;
}) {
  const call = useCall();
  const create = useFolderAction(id, dir, chat, () => call("files.mkdir", { path: dir }));
  const may = useMay("files.mkdir");
  const available = useHas("files.mkdir");
  if (!available || !may) return null;
  return (
    <>
      <Button
        className="h-auto min-h-8 max-w-full whitespace-normal wrap-anywhere"
        busy={create.isPending}
        onClick={() => create.mutate(undefined, { onSuccess: done })}
      >
        {t("Create {folder}", { folder: dir })}
      </Button>
      {create.error && <ErrorNote error={create.error} />}
    </>
  );
}
