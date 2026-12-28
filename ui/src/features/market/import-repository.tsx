import { GitFork } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import {
  asError,
  useCall,
  useCurrentServer,
  useHasAll,
  useOperations,
  useStatus,
  useWorkspace,
  type OpName,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input } from "@/kit";
import { useOwner } from "@/shell/role";
import { PackReview } from "./skill-pack-review";
import {
  repositoryPreviewOp,
  reviewRepository,
  type RepositoryReview,
  type RepositorySnapshot,
  type RepositorySource,
} from "./repository-plugin";

export function ImportRepository() {
  const owner = useOwner();
  const can = useHasAll(["skills.save", "skills.list", "skills.get", "agents.list", "mcp.list", "mcp.add"]);
  const operations = useOperations();
  const status = useStatus();
  const server = useCurrentServer();
  const ws = useWorkspace();
  if (!owner || !can || !operations.data?.has(repositoryPreviewOp) || status.state === "denied") return null;
  return <Entry key={JSON.stringify([server.id, ws.id])} />;
}

function Entry() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" icon={GitFork} onClick={() => setOpen(true)}>
        {t("Import repository plugin")}
      </Button>
      {open && <Picker close={() => setOpen(false)} />}
    </>
  );
}

function Picker({ close }: { close: () => void }) {
  const call = useCall();
  const [source, setSource] = useState<RepositorySource>({ repository: "", revision: "", folder: "" });
  const [previewed, setPreviewed] = useState<{ review: RepositoryReview; call: typeof call }>();
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const [loading, setLoading] = useState<{ call: typeof call }>();
  const busy = loading?.call === call;
  const pending = useRef<AbortController | undefined>(undefined);
  useLayoutEffect(
    () => () => {
      pending.current?.abort();
      pending.current = undefined;
    },
    [call],
  );

  const revision = source.revision.trim().toLowerCase();
  const valid = !!source.repository.trim() && /^[a-f0-9]{40}$/.test(revision);
  function edit(key: keyof RepositorySource, value: string) {
    setSource((old) => ({ ...old, [key]: value }));
    setError(undefined);
  }

  async function preview() {
    if (pending.current || !valid) return;
    const read = new AbortController();
    pending.current = read;
    setLoading({ call });
    setError(undefined);
    try {
      // This operation is discovered at runtime. The release build regenerates its contract.
      const snapshot = (await call(
        repositoryPreviewOp as OpName,
        source as never,
        read.signal,
      )) as RepositorySnapshot;
      if (read.signal.aborted) return;
      const repository = source.repository
        .trim()
        .replace(/\/$/, "")
        .replace(/\.git$/, "");
      if (
        snapshot.repository !== repository ||
        snapshot.revision !== revision ||
        snapshot.folder !== source.folder.trim()
      ) {
        setError(asError(new Error("Repository preview did not match the request")));
        return;
      }
      const prepared = await reviewRepository(snapshot);
      if (!read.signal.aborted) setPreviewed({ review: prepared, call });
    } catch (e) {
      if (!read.signal.aborted) setError(asError(e));
    } finally {
      if (pending.current === read) {
        pending.current = undefined;
        setLoading(undefined);
      }
    }
  }

  const review = previewed?.call === call ? previewed.review : undefined;
  if (review)
    return (
      <PackReview
        entries={review.skills}
        repository={review}
        authorized
        close={close}
        reset={() => setPreviewed(undefined)}
      />
    );
  return (
    <Dialog
      open
      title={t("Import repository plugin")}
      onOpenChange={(open) => !open && close()}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" disabled={!valid} busy={busy} onClick={() => void preview()}>
            {t("Preview revision")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <p>{t("Choose a public GitHub repository and the commit you want to review.")}</p>
        <Field label={t("GitHub repository URL")}>
          <Input
            autoFocus
            dir="ltr"
            value={source.repository}
            disabled={busy}
            maxLength={265}
            onChange={(e) => edit("repository", e.target.value)}
          />
        </Field>
        <Field label={t("Commit SHA")} hint={t("Use the full 40-character commit SHA from GitHub.")}>
          <Input
            dir="ltr"
            value={source.revision}
            disabled={busy}
            maxLength={42}
            spellCheck={false}
            onChange={(e) => edit("revision", e.target.value)}
          />
        </Field>
        <Field
          label={t("Repository subfolder")}
          hint={t("Leave blank to review the repository root.")}
          optional
        >
          <Input
            dir="ltr"
            value={source.folder}
            disabled={busy}
            maxLength={260}
            spellCheck={false}
            onChange={(e) => edit("folder", e.target.value)}
          />
        </Field>
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
