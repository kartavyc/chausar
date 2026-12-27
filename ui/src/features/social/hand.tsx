import { useState } from "react";
import type { ByHand as Item, File, PostView, PostFile } from "@/contracts";
import { useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, List, Row, Section, StateLabel } from "@/kit";
import { useFiles } from "@/engine/files";
import { useMay } from "@/shell/role";
import { PostDialog } from "./post";
import { POST_STATES, stateOf, first, when } from "./words";

/** What is left to post by hand: the file and the words ready, and the person says when it is done. */
export function ByHand() {
  const list = useOp("social.today", {});
  const [open, setOpen] = useState<string | null>(null);
  const items = list.data ?? [];
  // Nothing to do by hand is nothing on the screen, not an empty heading.
  if (items.length === 0) return null;
  return (
    <Section title={t("To post by hand")}>
      <List>
        {items.map((i) => (
          <Row
            key={i.post.id}
            title={first(i.post.text) || t("A picture")}
            sub={[when(i.post.due_at), i.post.platform].join(" · ")}
            meta={<StateLabel state={stateOf(i.post)} words={POST_STATES} />}
            onOpen={() => setOpen(i.post.id)}
            stack
          />
        ))}
      </List>
      {open && <PostDialog id={open} onClose={() => setOpen(null)} />}
    </Section>
  );
}

/** The steps for one post, its words ready to copy, and where its file is. */

export function Steps({ item, p }: { item?: Item; p: PostView }) {
  const [copied, show] = useState<string | null>();
  const steps = item?.steps.filter((s) => !s.startsWith("Open the file"));
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(p.text);
      show(p.text);
    } catch {
      show(null);
    }
  };
  return (
    <div className="space-y-3">
      {steps && (
        <ol className="list-decimal pl-5 text-fg2">
          {steps.map((s) => (
            <li key={s}>{stepWords(s, p.platform, p.file?.name, p.file?.path)}</li>
          ))}
        </ol>
      )}
      <div className="flex flex-wrap gap-2">
        {p.text && (
          <Button size="sm" onClick={() => void copy()}>
            {t("Copy the words")}
          </Button>
        )}
        {p.file && <PostDownload key={p.file.id + p.file.sha256} file={p.file} />}
      </div>
      {copied && copied === p.text && (
        <span className="text-sm text-fg2" role="status">
          {t("The words are copied.")}
        </span>
      )}
      {copied === null && <p role="alert">{t("Could not copy. Select and copy the words above.")}</p>}
    </div>
  );
}

function matches(original: PostFile, current: File) {
  return (
    current.id === original.id &&
    current.state === "live" &&
    !current.withheld &&
    !current.draft &&
    !current.missing?.length &&
    !!original.sha256 &&
    original.sha256 === current.sha256 &&
    original.name === current.name &&
    current.version > 0
  );
}

function PostDownload({ file }: { file: PostFile }) {
  const may = useMay("files.get");
  const latest = useOp("files.get", { id: file.id }, { enabled: may, topics: ["files"] });
  const call = useCall();
  const files = useFiles();
  const [busy, working] = useState(false);
  const [failed, fail] = useState(false);
  if (!may) return null;
  if (latest.error || (latest.data && !matches(file, latest.data)))
    return (
      <p role="status" className="text-sm text-fg2">
        {t("The original file changed or is unavailable. Review it in Files before posting.")}
      </p>
    );
  const download = async () => {
    if (busy) return;
    working(true);
    fail(false);
    try {
      // Recheck at the click, then request only the verified version.
      const current = await call("files.get", { id: file.id });
      if (!matches(file, current)) {
        fail(true);
        return;
      }
      await files.save(file.id, file.name, current.version);
    } catch {
      fail(true);
    } finally {
      working(false);
    }
  };
  return (
    <>
      <Button size="sm" disabled={!latest.data} busy={busy} onClick={() => void download()}>
        {t("Download post file")}
      </Button>
      {failed && (
        <p role="alert">{t("Could not download this exact file. Check it in Files and try again.")}</p>
      )}
    </>
  );
}

/** The engine's steps, said in this language. */
function stepWords(s: string, platform: string, name?: string, path?: string): string {
  if (s.startsWith("Open the file"))
    return t("Open the file {name} in Files: {path}.", { name: name ?? "", path: path ?? "" });
  if (s.startsWith("Post the words")) return t("Post the words below on {platform}.", { platform });
  if (s.startsWith("Add the picture description"))
    return t("Add the picture description where the platform asks for it.");
  if (s.startsWith("Look at the account first")) return t("Look at the account first: it may be up already.");
  if (s.startsWith("Then say you posted it"))
    return t("Then say you posted it, with its address if you have it.");
  return s;
}
