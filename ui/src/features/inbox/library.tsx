import { Bookmark, PenLine, Plus, Signature, Trash2 } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { InboxLibrary, ReplySnippet } from "@/contracts";
import { asError, useHas, useCall, type EngineError } from "@/engine";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, SearchField, Textarea, Waiting, cx } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { t } from "@/i18n";

type Props = {
  route: string;
  thread: string;
  recipient: string;
  busy: boolean;
  text: string;
  insert: (text: string) => void;
};

export function SavedReplies(props: Props) {
  const has = useHas("inbox.reply_library");
  const may = useMay("inbox.reply_library");
  const [show, open] = useState(0);
  if (!has || !may) return null;
  return (
    <>
      <Button icon={Bookmark} size="sm" disabled={props.busy} onClick={() => open(1)}>
        {t("Saved replies")}
      </Button>
      {show > 0 && (
        <Library
          key={JSON.stringify([props.route, props.thread, show])}
          {...props}
          close={() => open(0)}
          reload={() => open((n) => n + 1)}
        />
      )}
    </>
  );
}

type Edit =
  { type: "reply"; index: number; title: string; body: string } | { type: "signature"; body: string };
const blank = (): Edit => ({ type: "reply", title: "", body: "", index: -1 });

function Library({
  thread,
  route,
  recipient,
  busy,
  text,
  insert,
  close,
  reload,
}: Props & { close: () => void; reload: () => void }) {
  const [snapshot, set] = useState<InboxLibrary>();
  const [query, search] = useState("");
  const [current, pick] = useState<number>();
  const [sign, include] = useState(false);
  const [edit, change] = useState<Edit>();
  const [deleting, remove] = useState(false);
  const [working, wait] = useState(false);
  const [different, warn] = useState(false);
  const [error, fail] = useState<EngineError>();

  const owner = useOwner();
  const call = useCall();
  const lock = useRef<AbortController | null>(null);
  const draft = useRef({ text, busy });
  useLayoutEffect(() => {
    draft.current = { text, busy };
  }, [text, busy]);

  // Keep these account-specific words out of browser storage and query caches.
  useEffect(() => {
    const ctl = new AbortController();
    call("inbox.reply_library", { thread_id: thread, route }, ctl.signal).then(
      (data) => {
        if (!ctl.signal.aborted) set(data);
      },
      (e) => {
        if (!ctl.signal.aborted) fail(asError(e));
      },
    );
    return () => {
      ctl.abort();
      lock.current?.abort();
      lock.current = null;
    };
  }, [call, thread, route]);

  const conversation = { thread_id: thread, route };
  const selected = current === undefined ? undefined : snapshot?.replies[current];
  const existing = !!snapshot?.signature && text.trimEnd().endsWith(snapshot.signature);
  const signature = sign && !existing ? snapshot?.signature : undefined;
  const insertText = [selected?.body, signature].filter(Boolean).join("\n\n");
  const prior =
    existing && snapshot ? text.trimEnd().slice(0, -snapshot.signature.length).trimEnd() : text.trimEnd();
  const combined = insertText
    ? [prior, insertText, existing ? snapshot?.signature : undefined].filter(Boolean).join("\n\n")
    : text;
  const choices =
    snapshot?.replies
      .map((item, index) => ({ item, index }))
      .filter(({ item }) =>
        (item.title + " " + item.body).toLowerCase().includes(query.trim().toLowerCase()),
      ) ?? [];
  const invalid =
    !!edit &&
    edit.type === "reply" &&
    (!edit.title.trim() ||
      !edit.body.trim() ||
      snapshot?.replies.some(
        (item, i) => i !== edit.index && item.title.toLowerCase() === edit.title.trim().toLowerCase(),
      ));
  const reset = () => {
    change(undefined);
    remove(false);
    fail(undefined);
  };
  const save = async () => {
    if (!snapshot || !edit || !owner || lock.current || different || (!deleting && invalid)) return;
    const controller = new AbortController();
    lock.current = controller;
    wait(true);
    fail(undefined);
    const replies = [...snapshot.replies];
    let signature = snapshot.signature;
    let choose: number | undefined;
    if (edit.type === "signature") signature = deleting ? "" : edit.body.trim();
    else if (deleting) replies.splice(edit.index, 1);
    else {
      const row: ReplySnippet = { title: edit.title, body: edit.body };
      choose = edit.index < 0 ? replies.length : edit.index;
      replies[choose] = row;
    }
    try {
      const updated = await call(
        "inbox.save_reply_library",
        { conversation, expected: snapshot.revision, replies, signature },
        controller.signal,
      );
      if (controller.signal.aborted) return;
      set(updated);
      search("");
      pick(edit.type === "signature" ? current : choose);
      if (edit.type === "signature") include(!!updated.signature);
      reset();
    } catch (e) {
      if (!controller.signal.aborted) {
        const problem = asError(e);
        fail(problem);
        if (problem.code === "conflict" || problem.code === "uncertain") warn(true);
      }
    } finally {
      if (!controller.signal.aborted) {
        lock.current = null;
        wait(false);
      }
    }
  };
  const apply = async () => {
    if (!snapshot || !insertText || busy || lock.current || different || edit) return;
    const ctl = new AbortController();
    lock.current = ctl;
    wait(true);
    fail(undefined);
    try {
      const latest = await call("inbox.reply_library", conversation, ctl.signal);
      if (ctl.signal.aborted) return;
      if (latest.revision !== snapshot.revision || text !== draft.current.text || draft.current.busy) {
        warn(true);
        return;
      }
      insert(combined);
      close();
    } catch (e) {
      if (!ctl.signal.aborted) fail(asError(e));
    } finally {
      if (!ctl.signal.aborted) {
        lock.current = null;
        wait(false);
      }
    }
  };
  const title =
    edit?.type === "signature"
      ? t("Business signature")
      : edit
        ? edit.index === -1
          ? t("New saved reply")
          : t("Edit saved reply")
        : t("Saved replies");
  const removable = edit && (edit.type === "signature" ? snapshot?.signature : edit.index >= 0);
  return (
    <Dialog
      open
      width="lg"
      title={title}
      onOpenChange={(v) => {
        if (!v && !working) close();
      }}
      about={
        snapshot
          ? t("From {account} to {person}", { account: snapshot.account, person: recipient })
          : undefined
      }
      actions={
        <>
          <Button kind="ghost" onClick={edit && !different ? reset : close} disabled={working}>
            {edit ? t("Cancel") : t("Close")}
          </Button>
          {different ? (
            <Button onClick={reload}>{t("Load latest replies")}</Button>
          ) : edit ? (
            <Button
              kind={deleting ? "danger" : "primary"}
              busy={working}
              disabled={!owner || (!deleting && (!!invalid || !edit.body.trim()))}
              onClick={() => void save()}
            >
              {deleting ? t("Confirm removal") : t("Save for team")}
            </Button>
          ) : (
            <Button kind="primary" busy={working} disabled={!insertText || busy} onClick={() => void apply()}>
              {t("Add to reply")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {error && <ErrorNote error={error} onRetry={snapshot ? undefined : reload} />}
        {different && (
          <p role="alert" className="text-sm text-fail">
            {t(
              "Something changed while you were reviewing. Reload to see the latest copy. Your reply is untouched.",
            )}
          </p>
        )}
        {!snapshot ? (
          !error && <Waiting rows={3} />
        ) : edit ? (
          <fieldset disabled={working || different || deleting} className="space-y-3">
            <p className="text-sm text-fg2">
              {t(
                "Teammates who draft from this account can use these words. Keep personal details, private signatures and passwords out.",
              )}
            </p>
            {edit.type === "reply" && (
              <Field
                label={t("Reply name")}
                error={
                  edit.title.trim() &&
                  snapshot.replies.some(
                    (item, i) =>
                      i !== edit.index && item.title.toLowerCase() === edit.title.trim().toLowerCase(),
                  )
                    ? t("Choose another name.")
                    : undefined
                }
              >
                <Input
                  value={edit.title}
                  maxLength={80}
                  onChange={(e) => change({ ...edit, title: e.target.value })}
                />
              </Field>
            )}
            <Field label={edit.type === "reply" ? t("Reply text") : t("Signature text")}>
              <Textarea
                rows={4}
                value={edit.body}
                maxLength={edit.type === "signature" ? 500 : 2000}
                onChange={(e) => change({ ...edit, body: e.target.value })}
              />
            </Field>
            {removable && !deleting && (
              <Button kind="ghost" size="sm" icon={Trash2} onClick={() => remove(true)}>
                {t("Remove for team")}
              </Button>
            )}
          </fieldset>
        ) : (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {snapshot.replies.length > 0 && (
                <div className="min-w-36 flex-1">
                  <SearchField
                    placeholder={t("Search saved replies")}
                    value={query}
                    onChange={(s) => {
                      search(s);
                      pick(undefined);
                    }}
                  />
                </div>
              )}
              {owner && (
                <>
                  <Button
                    icon={Plus}
                    size="sm"
                    disabled={working || snapshot.replies.length >= 40}
                    onClick={() => change(blank())}
                  >
                    {t("New saved reply")}
                  </Button>
                  <Button
                    icon={Signature}
                    size="sm"
                    disabled={working}
                    onClick={() => change({ type: "signature", body: snapshot.signature })}
                  >
                    {t("Business signature")}
                  </Button>
                </>
              )}
            </div>
            <div className="grid min-w-0 gap-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.15fr)]">
              <div className="space-y-1 overflow-auto max-h-44 sm:max-h-72">
                {!choices.length && (
                  <p className="p-3 text-sm text-fg2">
                    {query ? t("No matching replies") : t("No saved replies for this account yet.")}
                  </p>
                )}
                {choices.map(({ item, index }) => (
                  <button
                    type="button"
                    key={index}
                    disabled={working}
                    className={cx(
                      "block w-full rounded-lg p-3 text-left focus-visible:-outline-offset-2",
                      index === current ? "bg-accent-soft" : "hover:bg-hover",
                    )}
                    aria-pressed={index === current}
                    onClick={() => pick(index === current ? undefined : index)}
                  >
                    <span className="block truncate font-medium">{item.title}</span>
                    <span className="line-clamp-2 text-sm wrap-anywhere text-fg2">{item.body}</span>
                  </button>
                ))}
              </div>
              <div className="min-w-0 space-y-2 rounded-lg border border-line bg-inner p-3">
                <div className="flex items-center justify-between gap-1 flex-wrap">
                  <strong className="text-sm">{t("Your reply")}</strong>
                  {owner && current !== undefined && selected && (
                    <Button
                      size="sm"
                      icon={PenLine}
                      disabled={working}
                      onClick={() => change({ type: "reply", index: current, ...selected })}
                    >
                      {t("Edit saved reply")}
                    </Button>
                  )}
                </div>
                <div className="max-h-60 overflow-auto whitespace-pre-wrap wrap-anywhere" dir="auto">
                  {combined || <p className="text-sm text-fg2">{t("Choose what to add to your draft.")}</p>}
                </div>
                {snapshot.signature && (
                  <Checkbox
                    checked={existing || sign}
                    disabled={existing || working}
                    label={existing ? t("Signature already included") : t("Include business signature")}
                    onChange={include}
                  />
                )}
              </div>
            </div>
            <p className="text-sm text-mute">
              {t(
                "You can edit the reply before sending. Your saved replies and signature stay on this server.",
              )}
            </p>
          </>
        )}
        {deleting && (
          <p role="alert">
            {t(
              "This removes the saved copy for everyone using this account. Earlier drafts and messages stay as they are.",
            )}
          </p>
        )}
      </div>
    </Dialog>
  );
}
