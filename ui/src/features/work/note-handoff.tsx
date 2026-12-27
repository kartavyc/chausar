import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, Users } from "lucide-react";
import { EngineError, useCall, useCurrentServer, useHas, useStatus, useWorkspace } from "@/engine";
import { currentServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Textarea } from "@/kit";
import { may, useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import {
  type Shelf,
  localFailure,
  type Note,
  notebookKey,
  replaceBook,
  titleSize,
  bodySize,
  valid,
  sensitive,
} from "./notebook";

export function HandoffNote({ shelf, note }: { shelf: Shelf; note: Note }) {
  const can = useCan();
  const connected = useStatus().state === "online";
  const creates = useHas("tasks.create") && can("tasks.create");
  const [review, show] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, fail] = useState("");
  const call = useCall();
  const workspace = useWorkspace();
  const server = useCurrentServer();
  const current = useRef(false);
  useEffect(() => {
    current.current = true;
    return () => {
      current.current = false;
    };
  }, []);
  const here = () => {
    const live = currentServer(servers.get());
    return current.current && live?.url === server.url && live.token === server.token;
  };
  const check = async () => {
    if (!note.shared || busy) return;
    const origin = note.shared.origin;
    setBusy(true);
    fail("");
    try {
      const tasks = await call("tasks.list", { limit: 1000 });
      const match = tasks.filter((x) => x.workspace_id === workspace.id && x.origin === origin);
      if (match.length !== 1 || !here()) {
        fail(t("Could not confirm a match. Check the work board before creating another task."));
        return;
      }
      await shelf.change(
        shelf.book.notes.map((n) =>
          n.id === note.id ? { ...n, shared: { origin, task: match[0]!.id } } : n,
        ),
      );
    } catch {
      fail(t("Could not check the task. Reopen your notes and try again."));
    } finally {
      setBusy(false);
    }
  };
  const send = async (title: string, brief?: string) => {
    if (!creates || !connected || note.shared || busy) return;
    setBusy(true);
    fail("");
    try {
      const me = await call("people.me", {});
      const spaces = await call("workspaces.list", {});
      if (
        !here() ||
        !may({ role: me.role, may: me.may ?? [] }, "tasks.create") ||
        notebookKey(server.url, workspace.id, me) !== shelf.scope ||
        !spaces.some((w) => w.id === workspace.id && w.name === workspace.name && w.state === "active")
      ) {
        fail(t("Access or workspace changed. Close this review and check again."));
        return;
      }
      // One claim per note, even across tabs. It contains no personal text or note IDs.
      const origin = "note:" + crypto.randomUUID();
      const claim = await replaceBook(
        shelf.scope,
        shelf.book,
        shelf.book.notes.map((n) => (n.id === note.id ? { ...n, shared: { origin } } : n)),
      );
      const dispatch = here();
      let next = claim;
      let problem = "";
      try {
        if (!dispatch) throw new EngineError({ code: "cancelled", message: "" });
        const created = await call("tasks.create", { origin, title, brief });
        if (created.origin === origin && created.workspace_id === workspace.id)
          next = await replaceBook(
            shelf.scope,
            claim,
            claim.notes.map((n) => (n.id === note.id ? { ...n, shared: { origin, task: created.id } } : n)),
          );
      } catch (e) {
        if (
          !dispatch ||
          (e instanceof EngineError &&
            ["denied", "invalid_input", "not_found", "not_allowed_now", "auth_required"].includes(e.code))
        ) {
          next = await replaceBook(shelf.scope, claim, shelf.book.notes);
          problem = t("Could not add this task. Check your access and review the details again.");
        }
        // A lost reply or failed local save must retain the claim. Do not resend.
      }
      if (here()) {
        shelf.accept(next);
        show(false);
        fail(problem);
      }
    } catch (e) {
      fail(e instanceof EngineError ? t("Reconnect and check your access before sharing.") : localFailure(e));
    } finally {
      setBusy(false);
    }
  };
  if (!note.shared && !creates) return null;
  return (
    <div className="mt-4 border-t border-line pt-4 text-sm text-fg2">
      {note.shared?.task ? (
        <>
          <Link
            to={"/work?panel=task:" + encodeURIComponent(note.shared.task)}
            className="inline-flex items-center gap-1 font-medium text-accent-text hover:underline"
          >
            {t("Open shared task")}
            <ArrowUpRight size={15} aria-hidden />
          </Link>
          <p>{t("Changes to this note stay on this device.")}</p>
        </>
      ) : note.shared ? (
        <>
          <p role="status">{t("Task creation is unconfirmed. This note won’t send again.")}</p>
          {can("tasks.list") && (
            <Button className="mt-2" disabled={!connected} busy={busy} onClick={() => void check()}>
              {t("Check for task")}
            </Button>
          )}
        </>
      ) : (
        <Button
          icon={Users}
          disabled={!connected}
          onClick={() => {
            fail("");
            show(true);
          }}
        >
          {t("Make a shared task")}
        </Button>
      )}
      {!connected && <p>{t("Reconnect to share or check a task.")}</p>}
      {problem && !review && (
        <p role="alert" className="mt-2 text-fail">
          {problem}
        </p>
      )}
      {review && (
        <Review
          note={note}
          workspace={workspace.name}
          host={new URL(server.url).host}
          busy={busy}
          enabled={creates && connected}
          problem={problem}
          close={() => {
            show(false);
            fail("");
          }}
          send={send}
        />
      )}
    </div>
  );
}

function Review({
  note,
  workspace,
  host,
  busy,
  enabled,
  problem,
  send,
  close,
}: {
  note: Note;
  workspace: string;
  host: string;
  busy: boolean;
  enabled: boolean;
  problem: string;
  send: (title: string, text?: string) => Promise<void>;
  close: () => void;
}) {
  const [title, name] = useState(note.title);
  const [include, allow] = useState(false);
  const [text, write] = useState(note.text);
  const content = { title: title.trim(), text: include ? text.trim() : "", state: note.state };
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
      title={t("Review shared task")}
      about={
        <span className="wrap-anywhere">
          {workspace} · {host}
        </span>
      }
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            busy={busy}
            kind="primary"
            disabled={!enabled || !valid(content)}
            onClick={() => void send(content.title, content.text || undefined)}
          >
            {t("Create shared task")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <p className="text-fg2">
          {t(
            "People and agents with access to this workspace can see the task below. It starts unassigned. Your original note stays on this device.",
          )}
        </p>
        <Field label={t("Shared title")}>
          <Input
            value={title}
            onChange={(e) => name(e.target.value)}
            maxLength={titleSize}
            disabled={busy}
            autoComplete="off"
            spellCheck={false}
          />
        </Field>
        {note.text.trim() && (
          <Checkbox
            checked={include}
            disabled={busy}
            onChange={allow}
            label={t("Include details from the note")}
          />
        )}
        {include && (
          <Field label={t("Shared details")}>
            <Textarea
              value={text}
              onChange={(e) => write(e.target.value)}
              maxLength={bodySize}
              disabled={busy}
              autoComplete="off"
              spellCheck={false}
            />
          </Field>
        )}
        {!enabled && <p role="alert">{t("Reconnect and check your access before sharing.")}</p>}
        {sensitive(content.title + "\n" + content.text) && (
          <p role="alert" className="text-sm text-fail">
            {t("Remove passwords, keys or codes before saving.")}
          </p>
        )}
        {problem && (
          <p role="alert" className="text-sm text-fail">
            {problem}
          </p>
        )}
      </div>
    </Dialog>
  );
}
