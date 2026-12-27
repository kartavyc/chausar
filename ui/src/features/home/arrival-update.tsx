import { CalendarClock, PencilLine, X } from "lucide-react";
import { useRef, useState } from "react";
import type { ArrivalConflict } from "@/contracts";
import { asError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, Textarea, clock, date, toastError } from "@/kit";
import { Link } from "@/shell/router";

// Keep these words out of the Home composer, saved drafts, and agent context.
// The keyed row (including its local editor) goes away with either source.
export function ArrivalUpdate({
  chat,
  pair,
  verify,
  refresh,
  disabled,
  dismiss,
}: {
  chat: string;
  pair: ArrivalConflict;
  verify: () => Promise<unknown>;
  refresh: () => void;
  disabled: boolean;
  dismiss: () => void;
}) {
  const [text, setText] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [status, report] = useState<"copied" | "manual">();
  const editor = useRef<HTMLTextAreaElement>(null);
  const zone = { timeZone: pair.timezone };
  const day = date(pair.meeting_at, zone);
  const meeting = clock(pair.meeting_at, zone);
  const arrival = clock(pair.arrival_at, zone);
  const source = (id: string) => `/chat/${encodeURIComponent(chat)}?message=${encodeURIComponent(id)}`;

  async function review() {
    setBusy(true);
    try {
      await verify();
      report(undefined);
      setText(
        t(
          "I expect to arrive at {arrival} on {day}, after our {meeting} meeting starts. Could we meet a little later?",
          { arrival, day, meeting },
        ),
      );
    } catch (e) {
      toastError(asError(e));
      refresh();
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    setBusy(true);
    try {
      await verify();
      if (!editor.current?.isConnected || !text || editor.current.value !== text) return;
      try {
        await navigator.clipboard.writeText(text);
        report("copied");
      } catch {
        report("manual");
      }
    } catch (e) {
      setText(undefined);
      toastError(asError(e));
      refresh();
    } finally {
      setBusy(false);
    }
  }

  return (
    <li className="flex min-w-0 flex-wrap items-center gap-2 py-2.5">
      <CalendarClock className="shrink-0 text-accent-text" size={17} aria-hidden />
      <div className="min-w-0 flex-[1_1_15rem]">
        <p className="font-medium">{t("You may arrive after the meeting starts")}</p>
        <p className="flex flex-wrap gap-x-3 text-sm text-fg2">
          <span>{day}</span>
          <Link className="text-link underline" to={source(pair.meeting_id)}>
            {t("Meeting at {time}", { time: meeting })}
          </Link>
          <Link className="text-link underline" to={source(pair.arrival_id)}>
            {t("Arrival at {time}", { time: arrival })}
          </Link>
        </p>
      </div>
      <div className="ml-auto flex items-center gap-1">
        <Button
          size="sm"
          icon={PencilLine}
          busy={busy && text === undefined}
          disabled={disabled}
          onClick={() => void review()}
        >
          {t("Review draft")}
        </Button>
        <IconButton
          size="sm"
          kind="ghost"
          icon={X}
          disabled={busy || disabled}
          label={t("Dismiss update")}
          onClick={dismiss}
        />
      </div>
      {text !== undefined && (
        <Dialog
          open
          onOpenChange={(open) => !open && setText(undefined)}
          title={t("Review draft")}
          about={t("Only in this window. Closing discards the draft. Nothing is sent.")}
          actions={
            <>
              <Button onClick={() => setText(undefined)}>{t("Discard draft")}</Button>
              <Button kind="primary" disabled={!text.trim()} busy={busy} onClick={() => void copy()}>
                {t("Copy draft")}
              </Button>
            </>
          }
        >
          <Field
            label={t("Message")}
            hint={t("Check the place and times in both messages. Times use {zone}.", { zone: pair.timezone })}
          >
            <Textarea
              ref={editor}
              autoFocus
              value={text}
              disabled={busy}
              rows={5}
              onChange={(event) => {
                report(undefined);
                setText(event.target.value);
              }}
            />
          </Field>
          {status === "copied" && <p role="status">{t("Draft copied")}</p>}
          {status === "manual" && <p role="alert">{t("Select the words and copy them here.")}</p>}
        </Dialog>
      )}
    </li>
  );
}
