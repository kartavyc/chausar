import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { cleanText } from "@/features/agents/names";
import { asError, type QuestionPart, useCall, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { locale, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, bytes, toast, toastError } from "@/kit";
import { usePlace } from "@/shell/router";
import { useMay, useRole } from "@/shell/role";

type LocalFileRequestRef = { id: string; conversation_id: string; message_id: string };
type LocalFileReview = {
  file_name: string;
  agent: string;
  conversation: string;
  reason: string;
  expires_at: number;
  remaining_ms: number;
  max_bytes: number;
};

declare module "@/contracts" {
  interface Ops {
    "messages.local_file_request": { input: LocalFileRequestRef; output: LocalFileReview };
    "messages.answer_local_file": {
      input: { request: LocalFileRequestRef; file?: { name: string; bytes_hex: string } };
      output: { ok: boolean };
    };
  }
}

export function LocalFileRequest({
  part,
  chat,
  message,
}: {
  part: QuestionPart;
  chat: string;
  message: string;
}) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const { path } = usePlace();
  return (
    <ReviewFile
      key={JSON.stringify([server.id, server.url, workspace.id, chat, message, part.id, path])}
      part={part}
      request={{ id: part.id, conversation_id: chat, message_id: message }}
    />
  );
}

function ReviewFile({ part, request }: { part: QuestionPart; request: LocalFileRequestRef }) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const member = useRole() === "member";
  const may = useMay("messages.answer_local_file");
  const review = useOp("messages.local_file_request", request, {
    enabled: member && may && !part.answer && !part.gone,
    topics: ["conversations", "agents", "runs", "devices"],
  });
  const info = review.data;
  const [expired, markExpired] = useState(false);
  const [settled, settle] = useState<string>();
  const done = settled || part.answer || part.gone;
  const open = member && may && !!info && !review.error && !done && !expired;

  useEffect(() => {
    if (!info) return;
    const delay = info.remaining_ms - (Date.now() - review.dataUpdatedAt);
    const timer = window.setTimeout(() => markExpired(true), Math.max(0, delay));
    return () => window.clearTimeout(timer);
  }, [info, review.dataUpdatedAt]);

  if (!done && !info) return null;
  const destination = info && (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
      <dt className="text-mute">{t("Server")}</dt>
      <dd className="wrap-anywhere">
        <bdi>{server.url}</bdi>
      </dd>
      <dt className="text-mute">{t("Workspace")}</dt>
      <dd className="wrap-anywhere">
        <bdi>{cleanText(workspace.name)}</bdi>
      </dd>
      <dt className="text-mute">{t("Agent")}</dt>
      <dd className="wrap-anywhere">
        <bdi>{cleanText(info.agent)}</bdi>
      </dd>
      <dt className="text-mute">{t("Conversation")}</dt>
      <dd className="wrap-anywhere">
        <bdi>{cleanText(info.conversation)}</bdi>
      </dd>
    </dl>
  );
  return (
    <div className="my-3 space-y-2 rounded-lg border border-line-strong bg-surface p-4">
      <p className="font-semibold">{t("Local file request")}</p>
      {done || !open || !info ? (
        <p role="status" className="text-sm text-fg2">
          {done
            ? said(done)
            : expired
              ? t("This local file request expired.")
              : t("This local file request is no longer open.")}
        </p>
      ) : (
        <>
          {destination}
          <p className="wrap-anywhere">
            <bdi>{info.file_name}</bdi>
          </p>
          <p dir="auto" className="text-sm text-fg2 wrap-anywhere">
            {info.reason}
          </p>
          <p className="text-sm text-mute">
            {t("UTF-8 text up to {size}. Expires at {time}.", {
              size: bytes(info.max_bytes),
              time: new Intl.DateTimeFormat(locale(), { timeStyle: "short" }).format(info.expires_at),
            })}
          </p>
          <FileChoice
            request={request}
            info={info}
            destination={destination}
            settle={settle}
            refresh={() => void review.refetch()}
          />
        </>
      )}
    </div>
  );
}

function FileChoice({
  request,
  info,
  destination,
  settle,
  refresh,
}: {
  request: LocalFileRequestRef;
  info: LocalFileReview;
  destination: ReactNode;
  settle: (result: string) => void;
  refresh: () => void;
}) {
  const call = useCall();
  const [selected, select] = useState<File>();
  const [busy, setBusy] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const operation = useRef<AbortController>(null);
  useLayoutEffect(() => () => operation.current?.abort(), [call]);

  async function answer(file?: File) {
    if (operation.current || (file && selected !== file)) return;
    const attempt = new AbortController();
    const { signal } = attempt;
    operation.current = attempt;
    setBusy(true);
    try {
      const latest = await call("messages.local_file_request", request, signal);
      signal.throwIfAborted();
      let content: { name: string; bytes_hex: string } | undefined;
      if (file) {
        if (file.name !== latest.file_name || file.size > latest.max_bytes) return;
        // A picker result holds only a File handle. Read it after the person confirms the share.
        const buffer = await file.arrayBuffer();
        signal.throwIfAborted();
        const bytes_hex = Array.from(new Uint8Array(buffer), (byte) =>
          byte.toString(16).padStart(2, "0"),
        ).join("");
        content = { name: file.name, bytes_hex };
      }
      await call("messages.answer_local_file", { request, file: content }, signal);
      settle(file ? "Local file submitted once." : "Local file request declined.");
    } catch (error) {
      if (!signal.aborted) {
        toastError(asError(error));
        refresh();
      }
    } finally {
      operation.current = null;
      if (!signal.aborted) {
        select(undefined);
        setBusy(false);
      }
    }
  }

  return (
    <>
      <input
        ref={picker}
        type="file"
        hidden
        accept="text/*,.txt,.md,.csv,.tsv,.json,.xml,.yaml,.yml,.toml,.log"
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (!file) return;
          if (file.name !== info.file_name) return toast(t("Choose the file named in the request."));
          if (file.size > info.max_bytes) return toast(t("Choose a UTF-8 text file up to 200 KB."));
          select(file);
        }}
      />
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={busy} onClick={() => picker.current?.click()}>
          {t("Choose local file")}
        </Button>
        <Button size="sm" disabled={busy} onClick={() => void answer()}>
          {t("Decline request")}
        </Button>
      </div>
      <Dialog
        open={!!selected}
        onOpenChange={(shown) => !shown && !busy && select(undefined)}
        title={t("Share this file once?")}
        about={t("The agent’s AI can read this file for the requested reply.")}
        actions={
          <>
            <Button disabled={busy} onClick={() => select(undefined)}>
              {t("Cancel")}
            </Button>
            <Button kind="primary" busy={busy} disabled={!selected} onClick={() => void answer(selected)}>
              {t("Share once")}
            </Button>
          </>
        }
      >
        {destination}
        {selected && (
          <p className="mt-2 wrap-anywhere">
            <bdi>{selected.name}</bdi> · {bytes(selected.size)}
          </p>
        )}
      </Dialog>
    </>
  );
}
