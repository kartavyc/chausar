import { useState } from "react";
import type { PostView } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Input, StateLabel, Textarea, Waiting, useNow } from "@/kit";
import { useMay } from "@/shell/role";
import { SavedResults } from "./reading";
import { posted } from "./results";
import { Steps } from "./hand";
import { Everything } from "./yes";
import { POST_STATES, stateOf, local, noteWords, problemWords, when } from "./words";

/** One post: what it says, what stops it, and what a person can do with it in its state. */
export function PostDialog({ id, onClose, notice }: { id: string; onClose: () => void; notice?: string }) {
  const post = useOp("social.get", { id }, { topics: ["social"] });
  const p = post.data;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      about={notice}
      title={p ? `${p.platform}, ${when(p.due_at)}` : t("A post")}
      width="lg"
    >
      {post.error ? (
        <ErrorNote error={post.error} onRetry={() => void post.refetch()} />
      ) : p ? (
        <Body p={p} onClose={onClose} />
      ) : (
        <Waiting rows={3} />
      )}
    </Dialog>
  );
}

function Body({ p, onClose }: { p: PostView; onClose: () => void }) {
  const [editing, setEditing] = useState(false);
  const note = noteWords(p);
  const mayYes = useMay("social.approve");
  const byHand = !p.connection_id;
  const open = ["draft", "needs_yes", "failed", "ready"].includes(p.state);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <StateLabel state={stateOf(p)} words={POST_STATES} />
        {p.client && <span className="text-mute">{p.client}</span>}
      </div>
      {note && <p className="text-fg2">{note}</p>}
      {p.problems.length > 0 && (
        <ul className="list-disc pl-5 text-fail">
          {p.problems.map((q) => (
            <li key={q.code + (q.detail ?? "")}>{problemWords(q)}</li>
          ))}
        </ul>
      )}
      {editing ? (
        <Edit p={p} onDone={() => setEditing(false)} />
      ) : (
        <Facts
          rows={[
            [
              t("Words"),
              <span key="w" className="whitespace-pre-wrap">
                {p.text}
              </span>,
            ],
            [
              t("Picture"),
              p.file ? (
                <span key="file" className="block max-w-full truncate" title={p.file.name}>
                  {p.file.name}
                </span>
              ) : null,
            ],
            [t("Picture description"), p.alt_text],
            [t("Picture web address"), p.public_url],
            [t("Account"), p.account ?? t("None: you post it by hand")],
            [t("Address of the post"), p.link],
          ]}
        />
      )}
      {posted(p) && <SavedResults key={p.id} post={p} />}
      {p.state === "unknown" && <Unknown p={p} onClose={onClose} />}
      {byHand && open && !editing && <Hand p={p} onClose={onClose} />}
      {!editing && open && (
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => setEditing(true)}>{t("Change")}</Button>
          <Cancel p={p} onClose={onClose} />
          {!byHand && mayYes && p.state === "ready" && <Now p={p} />}
        </div>
      )}
    </div>
  );
}

function Cancel({ p, onClose }: { p: PostView; onClose: () => void }) {
  const cancel = useAction("social.cancel", { onSuccess: onClose });
  return (
    <Button kind="danger" busy={cancel.isPending} onClick={() => cancel.mutate({ id: p.id })}>
      {t("Cancel it")}
    </Button>
  );
}

/** Post now: read in full and said yes to, not at its time. */
function Now({ p }: { p: PostView }) {
  const [asking, setAsking] = useState(false);
  const read = useOp("social.to_read", { post_ids: [p.id] }, { enabled: asking });
  const now = useAction("social.publish_now", { onSuccess: () => setAsking(false) });
  return (
    <>
      <Button onClick={() => setAsking(true)}>{t("Post it now")}</Button>
      {asking && (
        <Dialog
          open
          onOpenChange={(o) => !o && setAsking(false)}
          title={t("Post it now")}
          about={t("It goes out as soon as you say yes, not at its time.")}
          width="lg"
          actions={
            <>
              <Button onClick={() => setAsking(false)}>{t("Not now")}</Button>
              <Button
                kind="primary"
                busy={now.isPending}
                why={read.data ? undefined : t("Read it first")}
                onClick={() => read.data && now.mutate({ id: p.id, seen: read.data.seen[p.id] })}
              >
                {t("Post it now")}
              </Button>
            </>
          }
        >
          {read.data ? <Everything shown={read.data.shown} due={[]} /> : <Waiting rows={3} />}
        </Dialog>
      )}
    </>
  );
}

/** A post whose outcome is not known: how to find out, and what to say once known. */
function Unknown({ p, onClose }: { p: PostView; onClose: () => void }) {
  const look = useAction("social.look_up");
  const not = useAction("social.not_posted");
  const done = useAction("social.done", { onSuccess: onClose });
  const [link, setLink] = useState("");
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap gap-2">
        <Button busy={look.isPending} onClick={() => look.mutate({ id: p.id })}>
          {t("Look on the account")}
        </Button>
        <Button busy={not.isPending} onClick={() => not.mutate({ id: p.id })}>
          {t("It is not up")}
        </Button>
      </div>
      <Field label={t("It is up. Its address")} optional>
        <Input value={link} onChange={(e) => setLink(e.target.value)} />
      </Field>
      <div>
        <Button
          busy={done.isPending}
          onClick={() => done.mutate({ id: p.id, link: link.trim() || undefined })}
        >
          {t("It is up")}
        </Button>
      </div>
    </div>
  );
}

/** A post without an account: its steps, and the person's word that it is posted. */
function Hand({ p, onClose }: { p: PostView; onClose: () => void }) {
  const now = useNow();
  const today = useOp("social.today", {}, { topics: ["social"] });
  const done = useAction("social.done", { onSuccess: onClose });
  const [link, setLink] = useState("");
  const item = today.data?.find((i) => i.post.id === p.id);
  return (
    <div className="flex flex-col gap-3">
      <Steps item={item} p={p} />
      {p.due_at > now && (
        <p className="text-sm text-fg2">
          {t("Planned for {date}. Only mark this as posted if you already published it.", {
            date: when(p.due_at),
          })}
        </p>
      )}
      <Field label={t("Address of the post")} optional hint={t("If you have it, so it can be found again.")}>
        <Input value={link} onChange={(e) => setLink(e.target.value)} />
      </Field>
      <div>
        <Button
          kind="primary"
          busy={done.isPending}
          onClick={() => done.mutate({ id: p.id, link: link.trim() || undefined })}
        >
          {t("I posted it")}
        </Button>
      </div>
    </div>
  );
}

/** Change words, description or time. A post that was said yes to loses its yes and the screen says so. */
function Edit({ p, onDone }: { p: PostView; onDone: () => void }) {
  const [text, setText] = useState(p.text);
  const [alt, setAlt] = useState(p.alt_text ?? "");
  const [at, setAt] = useState(local(p.due_at));
  const change = useAction("social.change");
  const move = useAction("social.move");
  const save = async () => {
    await change.mutateAsync({ id: p.id, text, alt_text: p.file ? alt : undefined });
    const ms = new Date(at).getTime();
    if (Number.isFinite(ms) && ms !== p.due_at) await move.mutateAsync({ id: p.id, due_at: ms });
    onDone();
  };
  return (
    <div className="flex flex-col gap-3">
      {p.state === "ready" && (
        <p className="text-fg2">{t("Changing it takes back your yes. You will say yes again.")}</p>
      )}
      <Field label={t("Words")}>
        <Textarea value={text} onChange={(e) => setText(e.target.value)} />
      </Field>
      {p.file && (
        <Field label={t("Picture description")}>
          <Input value={alt} onChange={(e) => setAlt(e.target.value)} />
        </Field>
      )}
      <Field label={t("When")}>
        <Input type="datetime-local" value={at} onChange={(e) => setAt(e.target.value)} />
      </Field>
      <div className="flex gap-2">
        <Button onClick={onDone}>{t("Leave it")}</Button>
        <Button
          kind="primary"
          busy={change.isPending || move.isPending}
          onClick={() => void save().catch(() => {})}
        >
          {t("Save")}
        </Button>
      </div>
    </div>
  );
}
