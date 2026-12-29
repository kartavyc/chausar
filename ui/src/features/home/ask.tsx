import { Paperclip, Plug } from "lucide-react";
import { type Ref, type RefObject, useEffect, useId, useImperativeHandle, useRef, useState } from "react";
import { useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { works } from "@/features/ai/ask";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";
import { AttachmentTray, useAttachments } from "@/features/chat/attachments";
import { useAgentMentions } from "@/features/chat/agent-mentions";
import { Composer, type ComposerHandle } from "@/features/chat/composer";
import { DraftOffer } from "@/features/chat/draft-offer";
import { DraftTools } from "@/features/chat/draft-tools";
import { park, useDraftKey } from "@/features/chat/drafts";
import { useStartChat } from "@/features/chat/send";
import { Choices } from "@/features/start/choices";
import { t } from "@/i18n";
import { Button, cx, Dialog, ErrorNote, IconButton, Tip, useStore, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { Begin } from "./begin";
import { Ideas } from "./ideas";
import { PrimaryButton, type Primary } from "./primary";
import { QuestionRecipient } from "./question-recipient";
import { AttachedUpdate } from "./updates";

export type HomeBox = Pick<ComposerHandle, "focus" | "pick">;

export function Ask({ home, fresh, box }: { home: Primary; fresh: boolean; box: RefObject<HomeBox | null> }) {
  const { active, target, choice } = home;
  const start = useStartChat();
  const [busy, setBusy] = useState(false);
  const canList = useMay("providers.list");
  const mayConnect = useMayConnectAI();
  const providers = useOp("providers.list", {}, { enabled: canList });
  // A teammate without access to the list can still use the owner's AI.
  const draftOnly = providers.isEnabled && (!providers.isSuccess || !providers.data.some(works));
  const [setup, setSetup] = useQueryValue("setup");
  const choosing = setup === "ai" && mayConnect;
  useEffect(() => {
    if (!choosing || draftOnly) return;
    setSetup(null);
    // The nested dialogs restore focus to their launchers when they close.
    // After that, resume the request, including when the example launched setup.
    window.setTimeout(() => box.current?.focus(), 0);
  }, [box, choosing, draftOnly, setSetup]);

  // Mount the right editor once. Swapping a temporary draft box for the
  // composer between focus and input loses the first edit after a reload.
  if (providers.isEnabled && providers.isPending) return <Waiting rows={2} />;

  const desktop = window.__CHAUSAR__?.platform === "desktop";
  const composer = (
    <Composer
      ref={(handle) => {
        box.current = handle;
      }}
      draftKey="home"
      autoFocus={desktop}
      checkingRecipient={home.checkingRecipient}
      placeholder={
        target ? t("Ask {name} to do something", { name: agentName(target) }) : t("Ask for something")
      }
      team={active}
      recipients={target ? [target] : []}
      onModeBusy={setBusy}
      recent={!desktop && <PrimaryButton home={home} busy={busy} />}
      homeSource={<AttachedUpdate home={home} />}
      onSend={async (d) => start(...(await home.prepare(d)))}
    />
  );
  return (
    <div
      className={cx(
        "min-w-0",
        fresh
          ? "[&_textarea[data-message]]:min-h-28 narrow:[&_textarea[data-message]]:min-h-24"
          : "[&_textarea[data-message]]:min-h-16",
      )}
    >
      {draftOnly ? (
        <>
          <DraftOnly ref={box} home={home} choose={mayConnect ? () => setSetup("ai") : undefined} />
          {providers.error && <ErrorNote error={providers.error} onRetry={() => providers.refetch()} />}
          {choosing && (
            <Dialog
              open
              onOpenChange={() => setSetup(null)}
              title={t("Choose an AI")}
              about={t("You’ll return to Home to review your draft. Connecting won’t send it.")}
            >
              <Choices />
            </Dialog>
          )}
        </>
      ) : desktop ? (
        <QuestionRecipient home={home} busy={busy}>
          {composer}
        </QuestionRecipient>
      ) : (
        composer
      )}
      {home.checkingRecipient && home.filled && !draftOnly && (
        <p role="status" className="mt-1 text-sm text-fg2">
          {t("Checking who will receive this draft.")}
        </p>
      )}
      {choice && !target && (
        <p role="status" className="mt-1 text-sm text-fg2">
          {home.filled
            ? t("This draft’s agent is unavailable. Choose another recipient or set this draft aside.")
            : t("Choose an active primary agent to start a chat.")}
        </p>
      )}
      <DraftOffer
        area="home"
        after={(file) => {
          box.current?.focus();
          if (file) box.current?.pick();
        }}
      />
      {fresh ? <Begin box={box} /> : <Ideas box={box} />}
    </div>
  );
}

/** The same Home draft, without any path to send, even by keyboard or voice. */
function DraftOnly({ home, choose, ref }: { home: Primary; choose?: () => void; ref: Ref<HomeBox> }) {
  const { source, filled } = home;
  const text = useStore(source, (d) => d.text);
  const tray = useAttachments(source, useDraftKey("home"), false);
  const input = useRef<HTMLTextAreaElement>(null);
  const files = useRef<HTMLInputElement>(null);
  const hint = useId();
  const focus = () => input.current?.focus();
  const mentions = useAgentMentions(source, home.active, focus);
  const pick = () => files.current?.click();
  useImperativeHandle(ref, () => ({ focus, pick }));
  const save =
    filled && !tray.uploading && !tray.hasLocal
      ? () => {
          park(source);
          focus();
        }
      : undefined;
  return (
    <>
      <div className="mb-3 flex flex-wrap items-center gap-x-4 gap-y-2">
        <p id={hint} className="min-w-44 flex-1 text-fg2">
          {choose ? t("Write a draft now. Connect an AI before sending.") : ownerConnects()}
        </p>
        {choose && (
          <Button icon={Plug} kind="primary" aria-haspopup="dialog" onClick={choose}>
            {t("Choose an AI")}
          </Button>
        )}
      </div>
      <div className="rounded-xl border border-field/60 bg-surface focus-within:border-accent-strong">
        <AttachedUpdate home={home} />
        {mentions.chips}
        <AttachmentTray state={tray} busy={false} />
        <textarea
          ref={input}
          data-message=""
          rows={2}
          value={text}
          onChange={(e) => source.set((d) => ({ ...d, text: e.target.value }))}
          onKeyDown={(e) => {
            if (e.key.toLowerCase() === "s" && (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && save) {
              e.preventDefault();
              save();
            }
          }}
          onPaste={(e) => {
            if (!e.clipboardData.files.length) return;
            e.preventDefault();
            tray.add(e.clipboardData.files);
          }}
          placeholder={t("Draft a request")}
          aria-label={t("Draft a request")}
          aria-describedby={hint}
          className="block max-h-64 w-full resize-none bg-transparent px-3.5 pt-3 pb-1 text-read outline-none [field-sizing:content]"
        />
        <DraftTools source={source} save={save} busy={false} focus={focus} />
        <div className="flex flex-wrap items-center gap-1 p-1.5">
          <input
            type="file"
            ref={files}
            multiple
            hidden
            onChange={(e) => {
              if (e.target.files) tray.add(e.target.files);
              e.target.value = "";
            }}
          />
          {tray.allowed && (
            <Tip
              text={
                tray.automatic
                  ? t("Attachments are saved in workspace Files immediately.")
                  : t("Files stay here until you send or save them.")
              }
            >
              <IconButton icon={Paperclip} label={t("Attach files")} plainTip onClick={pick} />
            </Tip>
          )}
          <PrimaryButton
            home={home}
            busy={tray.uploading}
            today={window.__CHAUSAR__?.platform === "desktop"}
          />
        </div>
      </div>
    </>
  );
}
