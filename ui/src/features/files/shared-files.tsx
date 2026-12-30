import { useQuery, useMutation } from "@tanstack/react-query";
import { ArrowLeft, Download, Upload } from "lucide-react";
import { useRef, useState } from "react";
import type { File as Stored, SharedFolder } from "@/contracts";
import { EngineError, useCall, useWorkspace } from "@/engine";
import { base64 } from "@/features/chat/voice";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, List, Waiting, toast } from "@/kit";
import { FileRow } from "./entry-row";
import { foldersFor } from "./shared-access";

function download(file: Stored, bytes: Uint8Array<ArrayBuffer>) {
  const href = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
  Object.assign(document.createElement("a"), { href, download: file.name }).click();
  setTimeout(() => URL.revokeObjectURL(href), 10000);
}

// Owner viewing the agent's selection. Recheck it around the read and discard
// cached bytes when the user leaves or the selection is no longer authorized.
export function SharedFiles({
  folder,
  agent,
  upload,
}: {
  folder: SharedFolder;
  agent?: string;
  upload?: boolean;
}) {
  const ws = useWorkspace().id;
  const call = useCall();
  const [file, open] = useState<Stored>();
  const pick = useRef<HTMLInputElement>(null);
  const query = useQuery({
    queryKey: ["shared-files", ws, agent, folder.path, file?.id, file?.version],
    gcTime: 0,
    retry: false,
    refetchOnMount: "always",
    meta: { topics: ["files", "agents", "devices", "workspaces"] },
    queryFn: async ({ signal }) => {
      const changed = () =>
        new EngineError({
          code: "conflict",
          message: t("This shared folder is no longer available. Choose another folder."),
        });
      async function verify() {
        if (!agent) return;
        const current = await call("files.shared_folders", {}, signal);
        if (!foldersFor(current, ws, agent).some((f) => f.path === folder.path)) throw changed();
      }
      await verify();
      if (file) {
        const out = await call(
          "files.read",
          { id: file.id, version: file.version, encoding: "base64" },
          signal,
        );
        await verify();
        if (
          out.file.workspace_id !== ws ||
          out.file.id !== file.id ||
          out.file.path !== file.path ||
          out.file.version !== file.version ||
          out.file.sha256 !== file.sha256 ||
          typeof out.base64 !== "string"
        )
          throw changed();
        const bytes = Uint8Array.from(atob(out.base64), (c) => c.charCodeAt(0));
        const text = /^(text\/|application\/(json|xml|yaml))/.test(file.mime)
          ? new TextDecoder().decode(bytes.slice(0, 262144))
          : undefined;
        return { bytes, text };
      }
      const rows = await call("files.list", { path: folder.path }, signal);
      await verify();
      return {
        entries: rows.filter(
          (e) =>
            e.file?.workspace_id === ws &&
            e.file.path === folder.path + "/" + e.name &&
            e.path === e.file.path,
        ),
      };
    },
  });
  const add = useMutation({
    mutationFn: async (f: File) => {
      if (f.size > 4 * 1024 * 1024)
        throw new EngineError({ code: "invalid_input", message: t("Choose a file up to 4 MB.") });
      return call("files.write", {
        path: folder.path + "/" + f.name.normalize(),
        base64: await base64(f),
        expect_version: 0,
      });
    },
    onSuccess: () => {
      toast(t("Saved"));
      void query.refetch();
    },
  });
  return (
    <div className="space-y-3 border-t border-line pt-3">
      {file ? (
        <Button icon={ArrowLeft} onClick={() => open(undefined)}>
          {t("Back to folder")}
        </Button>
      ) : (
        upload && (
          <div className="flex flex-wrap items-center gap-2">
            <input
              hidden
              ref={pick}
              type="file"
              onChange={(e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (f) add.mutate(f);
              }}
            />
            <Button icon={Upload} busy={add.isPending} onClick={() => pick.current?.click()}>
              {t("Add a file")}
            </Button>
            <span className="text-sm text-fg2">{t("Up to 4 MB. Existing files are kept.")}</span>
          </div>
        )
      )}
      {add.error && <ErrorNote error={add.error} />}
      {query.isFetching ? (
        <Waiting />
      ) : query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : file && query.data?.bytes ? (
        <div className="space-y-2">
          <p className="wrap-anywhere">
            <bdi>{file.name}</bdi>
          </p>
          <Button size="sm" icon={Download} onClick={() => download(file, query.data.bytes!)}>
            {t("Download")}
          </Button>
          {query.data.text !== undefined && (
            <>
              <pre className="max-h-96 overflow-auto whitespace-pre-wrap wrap-anywhere">
                {query.data.text}
              </pre>
              {file.size > 262144 && <p>{t("Only the start is shown.")}</p>}
            </>
          )}
        </div>
      ) : query.data?.entries?.length ? (
        <List>
          {query.data.entries.map((e) => (
            <FileRow key={e.path} e={e} go={() => open(e.file ?? undefined)} />
          ))}
        </List>
      ) : (
        <Empty title={t("This folder is empty")} />
      )}
    </div>
  );
}
