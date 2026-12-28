import { Quote, X } from "lucide-react";
import { use, useState } from "react";
import type { Message } from "@/contracts";
import { useOp, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Input, preserveMovedFocus } from "@/kit";
import { useMay } from "@/shell/role";
import { AddQuote } from "./quote-context";
import {
  type CheckedQuote,
  excerpt,
  maxComment,
  maxPassage,
  pickPassage,
  quoteKey,
  quoteSource,
} from "./message-quote-range";

export function useCheckedQuotes() {
  const schema = useOperations().data?.get("messages.send")?.input_schema;
  if (!schema || typeof schema !== "object" || !("properties" in schema)) return false;
  const properties = schema.properties;
  return !!properties && typeof properties === "object" && "quotes" in properties;
}

export function QuoteMessageAction({ message }: { message: Message }) {
  const add = use(AddQuote);
  const supported = useCheckedQuotes();
  const [open, setOpen] = useState(false);
  if (!add || !supported || quoteSource(message).length === 0) return null;
  return (
    <>
      <IconButton size="sm" icon={Quote} label={t("Quote a passage")} onClick={() => setOpen(true)} />
      {open && (
        <SourcePicker
          id={message.id}
          chat={message.conversation_id}
          close={() => setOpen(false)}
          choose={(quote) => {
            if (add(quote) === false) return false;
            setOpen(false);
            return true;
          }}
        />
      )}
    </>
  );
}

function SourcePicker({
  id,
  chat,
  close,
  choose,
}: {
  id: string;
  chat: string;
  close: () => void;
  choose: (quote: CheckedQuote) => boolean;
}) {
  const source = useSource(id, chat);
  return <PassagePicker {...source} close={close} choose={choose} />;
}

function useSource(id: string, chat: string) {
  const ws = useWorkspace();
  const allowed = useMay("messages.get");
  const query = useOp(
    "messages.get",
    { id },
    { enabled: allowed, topics: ["privacy", "devices", "conversations"] },
  );
  const message = query.data;
  return {
    message:
      allowed &&
      !query.error &&
      message?.id === id &&
      message.workspace_id === ws.id &&
      message.conversation_id === chat
        ? message
        : undefined,
    loading: allowed && query.isFetching && !message,
  };
}

function PassagePicker({
  message,
  loading,
  close,
  choose,
}: {
  message?: Message;
  loading?: boolean;
  close: () => void;
  choose: (quote: CheckedQuote) => boolean;
}) {
  const [selection, setSelection] = useState<CheckedQuote>();
  const [tooLong, setTooLong] = useState(false);
  const sources = message ? quoteSource(message) : [];
  const picked = selection && selection.revision === message?.updated_at ? selection : undefined;
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      onCloseAutoFocus={preserveMovedFocus}
      title={t("Quote a passage")}
    >
      {sources.length && message ? (
        <>
          <p className="text-sm text-fg2">{t("Select the words you want to quote.")}</p>
          {sources.map(({ index, text }, i) => {
            // Textarea normalizes CRLF. Translate its offsets back into the original text.
            const display = text.replace(/\r\n?/g, "\n");
            const originalOffset = (offset: number) => {
              let extra = 0;
              for (const match of text.matchAll(/\r\n/g)) {
                if (match.index - extra >= offset) break;
                extra++;
              }
              return offset + extra;
            };
            return (
              <textarea
                key={`${message.updated_at}:${index}`}
                aria-label={t("Original message text {n}", { n: i + 1 })}
                readOnly
                value={display}
                rows={Math.min(10, Math.max(3, Math.ceil(text.length / 80)))}
                dir="auto"
                className="w-full rounded-md border border-line px-3 py-2 text-read"
                onSelect={(event) => {
                  const { selectionStart, selectionEnd } = event.currentTarget;
                  const start = originalOffset(selectionStart);
                  const end = originalOffset(selectionEnd);
                  setTooLong(end - start > maxPassage);
                  setSelection(pickPassage(message, index, start, end));
                }}
              />
            );
          })}
          {tooLong && <p role="status">{t("Select up to 2,000 characters for each passage.")}</p>}
          <Button
            kind="primary"
            disabled={!picked}
            onClick={() => {
              if (picked) choose(picked);
            }}
          >
            {t("Add passage")}
          </Button>
        </>
      ) : (
        <p role="status">
          {loading ? t("Checking the original message") : t("Original passage unavailable")}
        </p>
      )}
    </Dialog>
  );
}

export function DraftQuoteList({
  quotes,
  chat,
  stale,
  change,
  remove,
}: {
  quotes: readonly CheckedQuote[];
  chat: string;
  stale?: ReadonlySet<string>;
  change?: (value: CheckedQuote, previous: CheckedQuote, reselected?: boolean) => boolean;
  remove?: (quote: CheckedQuote, keepComment: boolean) => void;
}) {
  if (!quotes.length) return null;
  return (
    <ol aria-label={t("Quoted passages")} className="max-h-80 space-y-2 overflow-auto px-3 pt-2">
      {quotes.map((quote, index) => (
        <DraftQuoteRow
          key={quoteKey(quote)}
          quote={quote}
          chat={chat}
          index={index}
          stale={stale?.has(quoteKey(quote))}
          change={change}
          remove={remove}
        />
      ))}
    </ol>
  );
}

function DraftQuoteRow({
  quote,
  chat,
  index,
  stale,
  change,
  remove,
}: {
  quote: CheckedQuote;
  chat: string;
  index: number;
  stale?: boolean;
  change?: (value: CheckedQuote, previous: CheckedQuote, reselected?: boolean) => boolean;
  remove?: (quote: CheckedQuote, keepComment: boolean) => void;
}) {
  const [review, setReview] = useState(false);
  const { message, loading } = useSource(quote.message_id, chat);
  const words = message && !stale ? excerpt(message, quote) : undefined;
  return (
    <li className="space-y-1 rounded-md border border-line p-2">
      <div className="flex items-start justify-between gap-2">
        <QuotePreview words={words} loading={loading} />
        {remove && (
          <IconButton
            size="sm"
            icon={X}
            label={t("Remove passage {n}", { n: index + 1 })}
            onClick={() => remove(quote, false)}
          />
        )}
      </div>
      {change ? (
        <Input
          aria-label={t("Comment for passage {n}", { n: index + 1 })}
          placeholder={t("Add a comment")}
          maxLength={maxComment}
          value={quote.comment}
          onChange={(event) => change({ ...quote, comment: event.currentTarget.value }, quote)}
        />
      ) : (
        quote.comment && (
          <p dir="auto" className="whitespace-pre-wrap wrap-anywhere text-sm">
            {quote.comment}
          </p>
        )
      )}
      {!words && !loading && change && remove && (
        <div className="flex flex-wrap gap-1">
          {message && quoteSource(message).length > 0 && (
            <Button size="sm" onClick={() => setReview(true)}>
              {t("Choose passage again")}
            </Button>
          )}
          {quote.comment.trim() && (
            <Button size="sm" onClick={() => remove(quote, true)}>
              {t("Move comment to message")}
            </Button>
          )}
        </div>
      )}
      {review && change && (
        <PassagePicker
          message={message}
          close={() => setReview(false)}
          choose={(replacement) => {
            if (!change(replacement, quote, true)) return false;
            setReview(false);
            return true;
          }}
        />
      )}
    </li>
  );
}

function QuotePreview({ words, loading }: { words?: string; loading: boolean }) {
  return words ? (
    <blockquote
      dir="auto"
      className="max-h-32 overflow-auto border-l-2 border-line-strong pl-2 text-sm whitespace-pre-wrap wrap-anywhere text-fg2"
    >
      {words}
    </blockquote>
  ) : (
    <p role="status" className="text-sm text-fg2">
      {loading ? t("Checking the original message") : t("Original passage unavailable")}
    </p>
  );
}

export function SentQuote({
  quote,
  chat,
  goTo,
}: {
  quote: CheckedQuote;
  chat: string;
  goTo: (id: string) => void;
}) {
  const { message, loading } = useSource(quote.message_id, chat);
  const words = message && excerpt(message, quote);
  return (
    <div className="my-2 space-y-1">
      <QuotePreview words={words} loading={loading} />
      {message && (
        <Button size="sm" kind="ghost" onClick={() => goTo(message.id)}>
          {t("Go to original message")}
        </Button>
      )}
      {quote.comment && (
        <p dir="auto" className="whitespace-pre-wrap wrap-anywhere text-sm">
          {quote.comment}
        </p>
      )}
    </div>
  );
}
