import { useLayoutEffect, useId, useState, useRef } from "react";
import type { MeetingCaptions, MeetingTranscript } from "@/contracts";
import { asError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Textarea } from "@/kit";
import { ReviewAnswer, type AnswerSource } from "./meeting-ai";

const POLL_MS = 10_000;
const MAX_CAPTION_MS = 60_000;
type UseDraft = (draft: string) => void | (() => void);
type Feed = {
  state: MeetingCaptions | "checking" | "interrupted" | "closed" | "unsupported";
  lines: MeetingTranscript["lines"];
  gap: boolean;
};

function feedStatus(state: Feed["state"], streaming: boolean) {
  switch (state) {
    case "checking":
      return t("Checking for live captions");
    case "pending":
      return streaming
        ? t("Waiting for live captions from Recall.ai.")
        : t("Recall.ai has no captions ready for this visit. They may become available after the meeting.");
    case "unavailable":
      return t("Recall.ai could not provide captions for this visit.");
    case "interrupted":
      return t("The live transcript was interrupted. Checking again shortly.");
    case "closed":
      return t("Live captions stopped. Check the participant’s status before starting again.");
    case "unsupported":
      return t("This engine does not support the live transcript.");
    case "ready":
      return t("Showing the latest available captions");
  }
}

/** Kept in the open visit, outside the request cache, with one pending read at a time. */
export function LiveTranscript({
  id,
  participant,
  streaming = false,
  watching,
  watch,
  use,
}: {
  id: string;
  participant: string;
  streaming?: boolean;
  watching: boolean;
  watch: (yes: boolean) => void;
  use?: UseDraft;
}) {
  const title = useId();
  return (
    <section className="flex flex-col gap-2 border-t border-line pt-3" aria-labelledby={title}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 id={title} className="font-semibold">
          {streaming ? t("Real-time captions") : t("Live transcript")}
        </h3>
        <Button size="sm" onClick={() => watch(!watching)}>
          {watching
            ? t("Stop viewing")
            : streaming
              ? t("Show real-time captions")
              : t("Show live transcript")}
        </Button>
      </div>
      {watching ? (
        <LiveFeed
          key={JSON.stringify([id, participant, streaming])}
          id={id}
          participant={participant}
          streaming={streaming}
          use={use}
        />
      ) : (
        <p className="text-sm text-fg2">
          {streaming
            ? t("The live caption view clears when you close it.")
            : t(
                "Read available captions from this visit. The live view and its suggestions are cleared when it closes.",
              )}
        </p>
      )}
    </section>
  );
}

function LiveFeed({
  id,
  participant,
  streaming,
  use,
}: {
  id: string;
  participant: string;
  streaming: boolean;
  use?: UseDraft;
}) {
  const call = useCall();
  const captions = useId();
  const [feed, show] = useState<Feed>({ state: "checking", lines: [], gap: false });
  const [copied, paste] = useState("");
  const [source, choose] = useState<AnswerSource>();
  // A copied answer belongs to the selected mention even if another question is opened.
  const copiedAnswer = useRef<{ line: string; clear: () => void } | undefined>(undefined);
  useLayoutEffect(() => {
    const answer = copiedAnswer.current;
    if (answer && !feed.lines.some((line) => line.ask === answer.line)) {
      answer.clear();
      copiedAnswer.current = undefined;
    }
  }, [feed.lines]);

  useLayoutEffect(() => {
    let poll: ReturnType<typeof setTimeout> | undefined;
    let expiry: ReturnType<typeof setTimeout> | undefined;
    let expire: (() => void) | undefined;
    let request: AbortController | undefined;

    function clearExpiry() {
      clearTimeout(expiry);
      expire = undefined;
    }

    function refreshExpiry() {
      expire?.();
    }

    function update(state: MeetingCaptions, lines: Feed["lines"], incomplete: boolean) {
      show((prior) => ({
        state,
        lines,
        gap: prior.gap || incomplete || (prior.state === "ready" && state !== "ready"),
      }));
      choose((prior) =>
        prior && "line" in prior && !lines.some((line) => line.ask === prior.line) ? undefined : prior,
      );
    }

    async function read() {
      refreshExpiry();
      const current = new AbortController();
      request = current;
      // Anchor the engine's remaining lifetimes to request start so delays cannot extend them.
      const wall = Date.now();
      const tick = performance.now();
      try {
        const input = { id, live_review: participant };
        const result = await call("meetings.transcript", input, current.signal);
        if (current.signal.aborted) return;
        clearExpiry();
        // A newer desktop can still connect to an engine that offers only archived captions.
        const state = "live" in result ? result.live : undefined;
        if (state !== "ready" && state !== "pending" && state !== "unavailable") {
          show({ state: "unsupported", lines: [], gap: false });
          return;
        }
        if (streaming && state === "ready") {
          let lines = result.lines.flatMap((line) => {
            const ms = line.valid_for_ms;
            return typeof ms === "number" && Number.isSafeInteger(ms) && ms >= 0 && ms <= MAX_CAPTION_MS
              ? [{ line, ms }]
              : [];
          });
          if (lines.length !== result.lines.length) {
            show({ state: "unsupported", lines: [], gap: false });
            return;
          }
          const count = lines.length;
          const incomplete = result.incomplete;
          expire = () => {
            clearTimeout(expiry);
            const elapsed = Math.max(Date.now() - wall, performance.now() - tick);
            lines = lines.filter(({ ms }) => ms > elapsed);
            update(
              lines.length ? "ready" : "pending",
              lines.map(({ line }) => line),
              incomplete || lines.length < count,
            );
            if (lines.length) {
              const next = Math.min(...lines.map(({ ms }) => ms));
              expiry = setTimeout(refreshExpiry, Math.ceil(next - elapsed));
            } else {
              expire = undefined;
            }
          };
          refreshExpiry();
        } else {
          update(state, state === "ready" ? result.lines : [], result.incomplete);
        }
        if (streaming && state === "unavailable") return;
      } catch (error) {
        if (current.signal.aborted) return;
        clearExpiry();
        const { code, data } = asError(error);
        if (
          code === "invalid_input" &&
          data &&
          typeof data === "object" &&
          "unknown_fields" in data &&
          Array.isArray(data.unknown_fields) &&
          data.unknown_fields.includes("live_review")
        ) {
          show({ state: "unsupported", lines: [], gap: false });
          return;
        }
        const closed =
          code === "conflict" || code === "not_found" || code === "denied" || code === "auth_required";
        show((prior) => ({ state: closed ? "closed" : "interrupted", lines: [], gap: !closed || prior.gap }));
        choose(undefined);
        paste("");
        if (closed) return;
      }
      poll = setTimeout(() => void read(), POLL_MS);
    }
    document.addEventListener("visibilitychange", refreshExpiry);
    window.addEventListener("focus", refreshExpiry);
    void read();
    return () => {
      copiedAnswer.current?.clear();
      request?.abort();
      clearTimeout(poll);
      clearExpiry();
      document.removeEventListener("visibilitychange", refreshExpiry);
      window.removeEventListener("focus", refreshExpiry);
    };
  }, [call, id, participant, streaming]);

  const chat = copied.trim();
  const addressed = /(?:^|[^\p{L}\p{M}\p{N}])(?:chausar|चौसर)(?=$|[^\p{L}\p{M}\p{N}])/iu.test(chat);
  const ready = feed.state === "ready" || feed.state === "pending" || feed.state === "unavailable";
  return (
    <>
      <p role="status" className="text-sm text-fg2">
        {streaming && use && feed.state === "ready"
          ? t("Latest captions and public chat mentions")
          : feedStatus(feed.state, streaming)}
        {feed.gap && (
          <span className="mt-1 block font-medium">{t("Some captions are missing from this view.")}</span>
        )}
      </p>
      {feed.lines.length > 0 && (
        <ol
          className="max-h-64 space-y-2 overflow-y-auto rounded-md bg-wash p-3 text-sm"
          aria-label={t("Speaker captions")}
          tabIndex={0}
        >
          {feed.lines.map((line, index) => (
            <li key={line.ask ?? index} className="space-y-1 wrap-anywhere">
              <p className="font-medium">
                {"chat" in line && line.chat === true && <span>{t("Public chat")} · </span>}
                <bdi>{line.name || t("Speaker {number}", { number: line.participant_id })}</bdi>
                {line.seconds != null && (
                  <span className="ml-2 font-normal text-fg2 tabular-nums">
                    {Math.floor(line.seconds / 60)}:{String(line.seconds % 60).padStart(2, "0")}
                  </span>
                )}
              </p>
              <p id={`${captions}-${index}`}>{line.text}</p>
              {(!streaming || (use && "chat" in line && line.chat === true)) && line.ask && (
                <Button
                  size="sm"
                  aria-describedby={`${captions}-${index}`}
                  aria-pressed={!!source && "line" in source && source.line === line.ask}
                  onClick={() => line.ask && choose({ line: line.ask })}
                >
                  {t("Review a private answer")}
                </Button>
              )}
            </li>
          ))}
        </ol>
      )}
      {!streaming && ready && use && (
        <>
          <Field
            label={t("Paste a chat message addressed to Chausar")}
            hint={t("Chausar does not receive incoming meeting chat.")}
          >
            <Textarea
              value={copied}
              maxLength={2000}
              maxRows={3}
              autoComplete="off"
              onChange={(e) => paste(e.target.value)}
            />
          </Field>
          <Button
            size="sm"
            className="self-start"
            disabled={!addressed}
            onClick={() => {
              if (!addressed) return;
              choose({ pasted: chat });
              paste("");
            }}
          >
            {t("Use chat message for a private answer")}
          </Button>
        </>
      )}
      {ready && use && source && (
        <div className="flex flex-col gap-2 rounded-md border border-line p-3">
          <h4 className="text-sm font-medium">{t("Private answer draft")}</h4>
          <p className="text-sm text-fg2 wrap-anywhere">
            {"pasted" in source ? source.pasted : feed.lines.find((line) => line.ask === source.line)?.text}
          </p>
          <ReviewAnswer
            id={id}
            participant={participant}
            source={source}
            use={(draft) => {
              const clear = use(draft);
              if (clear && "line" in source) copiedAnswer.current = { line: source.line, clear };
            }}
          />
        </div>
      )}
    </>
  );
}
