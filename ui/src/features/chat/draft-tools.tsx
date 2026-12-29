import { MoreAction, type ComposerMore } from "./composer-more";
import { SavedTool } from "./use-tool-choice";
import { Archive, Files, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, preserveMovedFocus, useStore } from "@/kit";
import { type DraftStore, hasContents, removeSaved, restore } from "./drafts";
import { contextLabel } from "./context-mentions";

export function DraftTools({
  more,
  source,
  save,
  busy,
  retryFailed,
  focus,
  inline,
}: {
  more?: ComposerMore;
  inline?: boolean;
  source: DraftStore;
  save?: () => void;
  busy: boolean;
  retryFailed?: boolean;
  focus: () => void;
}) {
  const [open, show] = useState(false);
  const [deleting, ask] = useState("");
  const openedDraft = useRef(false);
  const draft = useStore(source);
  const { saved, unsaved } = draft;
  const recovering = draft.channelReceipt?.review;
  const doubtful = recovering || saved.some((s) => s.uncertain);
  const full = hasContents(draft);
  if (busy || (!save && !saved.length && !unsaved)) return null;
  return (
    <div
      className={
        inline ? "contents text-sm text-fg2" : "flex flex-wrap items-center gap-2 px-3 pt-2 text-sm text-fg2"
      }
    >
      {unsaved && (
        <p role="alert" className="order-first w-full px-1 py-1 text-fail">
          {t("This device could not save the draft. Copy your text before leaving.")}
        </p>
      )}
      {doubtful && (
        <p role="status" className="order-first w-full px-1 py-1">
          {recovering
            ? draft.channelReceipt?.direct
              ? retryFailed
                ? t(
                    "We couldn’t confirm delivery. Check the chat. If you took this message back, set this copy aside.",
                  )
                : t("Delivery was not confirmed. Retrying keeps any later edits.")
              : t("Delivery was not confirmed. Retry with the original team or set this draft aside.")
            : t("Delivery was not confirmed. Check the conversation before sending again.")}
        </p>
      )}
      {save &&
        !unsaved &&
        (more ? (
          <MoreAction
            more={more}
            slot="save"
            icon={Archive}
            label={t("Set aside")}
            shortcut="mod+s"
            onSelect={save}
          />
        ) : inline ? (
          <IconButton icon={Archive} label={t("Set aside")} shortcut="mod+s" onClick={save} />
        ) : (
          <Button kind="ghost" size="sm" icon={Archive} onClick={save} title={t("Set aside this draft")}>
            {t("Set aside")}
          </Button>
        ))}
      {saved.length > 0 && (
        <MoreAction
          more={doubtful ? undefined : more}
          slot="drafts"
          icon={Files}
          label={t("Saved drafts ({n})", { n: saved.length })}
          onSelect={() => show(true)}
        >
          <Button
            size="sm"
            kind={inline ? "ghost" : "plain"}
            onClick={() => show(true)}
            aria-label={t("Saved drafts ({n})", { n: saved.length })}
            title={t("Saved drafts ({n})", { n: saved.length })}
            className={inline ? "gap-1 px-1.5! touch:h-10" : undefined}
          >
            {inline && <Files size={16} aria-hidden />}
            <span className={inline ? "hidden @min-[38rem]/controls:inline" : undefined}>
              {t("Saved drafts ({n})", { n: saved.length })}
            </span>
            {inline && (
              <span aria-hidden className="text-xs tabular-nums @min-[38rem]/controls:hidden">
                {saved.length}
              </span>
            )}
          </Button>
        </MoreAction>
      )}
      {open && (
        <Dialog
          open
          onOpenChange={show}
          onCloseAutoFocus={(event) => {
            preserveMovedFocus(event);
            if (!openedDraft.current) return;
            openedDraft.current = false;
            if (event.defaultPrevented) return;
            event.preventDefault();
            focus();
          }}
          title={t("Saved drafts")}
          about={
            full
              ? t("Opening one sets your current draft aside. Nothing is sent.")
              : t("Only on this device, for this chat.")
          }
        >
          <ul className="divide-y divide-line">
            {saved.map((entry) => (
              <li key={entry.id} className="flex flex-col gap-2 py-3">
                {entry.uncertain && (
                  <span className="text-sm font-medium text-fail">{t("Delivery not confirmed")}</span>
                )}
                {entry.replyTo !== undefined && <p className="text-sm text-fg2">{t("Reply to a message")}</p>}
                {!!entry.quotes?.length && (
                  <p className="text-sm text-fg2">{t("Quoted passages ({n})", { n: entry.quotes.length })}</p>
                )}
                {entry.mentions?.map((mention, index) => (
                  <p key={index} className="truncate text-sm text-fg2">
                    <bdi>@{mention.label}</bdi>
                  </p>
                ))}
                {entry.contextMentions?.map(({ kind, id }, index) => (
                  <p key={index} className="truncate text-sm text-fg2">
                    {contextLabel(kind)}
                    {id && ` · ${id.slice(-8)}`}
                  </p>
                ))}
                {entry.tab && (
                  <p className="truncate text-sm text-fg2">
                    {t("Browser tab")} · {entry.tab.id.slice(-6)}
                  </p>
                )}
                {entry.tool && (
                  <p className="truncate text-sm text-fg2">
                    {t("Requested tool")} · <SavedTool request={entry.tool} />
                  </p>
                )}
                {entry.skill && (
                  <p className="truncate text-sm text-fg2">
                    {t("Requested skill")} · {entry.skill.name}
                  </p>
                )}
                {entry.text && <p className="line-clamp-4 whitespace-pre-wrap wrap-anywhere">{entry.text}</p>}
                {!!entry.files.length && (
                  <p className="text-sm wrap-anywhere text-mute">
                    {entry.files.map((f) => f.name).join(", ")}
                  </p>
                )}
                <div className="flex flex-wrap items-center gap-2">
                  {deleting === entry.id ? (
                    <>
                      <Button
                        size="sm"
                        kind="danger"
                        onClick={() => {
                          removeSaved(source, entry.id);
                          ask("");
                          if (saved.length === 1) show(false);
                        }}
                      >
                        {t("Delete draft")}
                      </Button>
                      <Button size="sm" onClick={() => ask("")}>
                        {t("Cancel")}
                      </Button>
                    </>
                  ) : (
                    <>
                      <Button
                        size="sm"
                        disabled={full && !save}
                        onClick={() => {
                          openedDraft.current = true;
                          restore(source, entry.id, "open");
                          show(false);
                        }}
                      >
                        {t("Open draft")}
                      </Button>
                      <IconButton
                        icon={Trash2}
                        size="sm"
                        label={t("Delete draft")}
                        onClick={() => ask(entry.id)}
                      />
                    </>
                  )}
                </div>
              </li>
            ))}
          </ul>
        </Dialog>
      )}
    </div>
  );
}
