import { useLayoutEffect, useRef, useState } from "react";
import type { AttachmentMessage, Connection, InboxMessage, MailBlock, Thread } from "@/contracts";
import { useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { mailTarget } from "./mail-organization";

const operation = "inbox.formatted_mail";

export function FormattedMail({
  thread,
  message,
  account,
}: {
  thread: Thread;
  message: InboxMessage;
  account?: Connection;
}) {
  const supported = useHasAll([operation]);
  const workspace = useWorkspace().id;
  const target = mailTarget(thread, message, account);
  const meta = message.meta as { approval_mailbox?: unknown } | null;
  if (
    !supported ||
    !target ||
    workspace !== thread.workspace_id ||
    typeof meta?.approval_mailbox !== "string"
  )
    return null;

  return <Reader key={target.version} thread_id={thread.id} message_id={message.id} />;
}

function Reader(target: AttachmentMessage) {
  const call = useCall();
  const pending = useRef<AbortController | undefined>(undefined);
  const [result, setResult] = useState<{ call: typeof call; view: MailBlock[] | "loading" | "failed" }>();
  const view = result?.call === call ? result.view : undefined;
  useLayoutEffect(() => {
    return () => {
      pending.current?.abort();
      pending.current = undefined;
    };
  }, [call]);

  async function open() {
    if (pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setResult({ call, view: "loading" });
    try {
      const blocks = await call(operation, target, request.signal);
      if (!request.signal.aborted) setResult({ call, view: blocks });
    } catch {
      if (!request.signal.aborted) setResult({ call, view: "failed" });
    } finally {
      if (pending.current === request) pending.current = undefined;
    }
  }

  return (
    <div className="mt-1">
      <Button size="sm" kind="ghost" onClick={() => void open()}>
        {t("View formatted email")}
      </Button>
      {view !== undefined && (
        <Dialog
          open
          width="lg"
          title={t("Formatted email")}
          about={t("Links are inactive. Only pictures included in this email can appear.")}
          onOpenChange={(show) => {
            if (show) return;
            pending.current?.abort();
            pending.current = undefined;
            setResult(undefined);
          }}
        >
          {view === "loading" ? (
            <p role="status">{t("Reading the original email")}</p>
          ) : view === "failed" ? (
            <p role="alert">
              {t("Couldn’t read the original email. Check the mailbox connection and try again.")}
            </p>
          ) : view.length === 0 ? (
            <p role="status">
              {t("No formatted view is available. Read the plain text in the conversation.")}
            </p>
          ) : (
            <article className="space-y-2 wrap-anywhere">
              {view.map((block, i) => (
                <div key={i} className={block.quote ? "border-l-2 border-field pl-3 text-fg2" : undefined}>
                  {block.heading ? (
                    <h3 className="text-lg font-semibold">{runs(block)}</h3>
                  ) : (
                    <p>{runs(block)}</p>
                  )}
                </div>
              ))}
            </article>
          )}
        </Dialog>
      )}
    </div>
  );
}

// Only fixed React elements. No sender-provided element names, URLs, attributes or event handlers.
function runs(block: MailBlock) {
  return block.spans.map(({ text, emphasis, strong, png }, index) => {
    if (
      typeof png === "string" &&
      png.length <= 4 * 1024 * 1024 &&
      /^iVBORw0KGgo[A-Za-z0-9+/]+={0,2}$/u.test(png)
    )
      return (
        <img
          key={index}
          alt={text}
          className="my-1 max-h-[60dvh] max-w-full object-contain"
          src={"data:image/png;base64," + png}
        />
      );
    const words = emphasis ? <em>{text}</em> : text;
    return strong ? <strong key={index}>{words}</strong> : <span key={index}>{words}</span>;
  });
}
