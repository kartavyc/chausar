import { Mic, Square } from "lucide-react";
import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef, useState } from "react";
import { useAction, useCall, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  Spinner,
  Textarea,
  bytes,
  comboOf,
  useShortcut,
} from "@/kit";
import { useCommands } from "@/shell/commands";
import { useMay } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { dictationHere } from "./shortcuts";
import { DictationLanguage } from "./speech-language";
import { Ear, base64, canHear, canRecord, listenIn, recording } from "./voice";
import { inputError, useVoiceInput } from "./voice-input";

type Editor = HTMLInputElement | HTMLTextAreaElement;
type Destination = { before: string; start: number; end: number; label: string };
type Props = {
  value: string;
  write: (next: string) => void;
  single?: boolean;
  rows?: number;
  maxLength?: number;
  autoFocus?: boolean;
  placeholder?: string;
  disabled?: boolean;
  "aria-label"?: string;
  onFocus?: () => void;
  onBlur?: () => void;
  onKeyDown?: (e: KeyboardEvent<Editor>) => void;
};

/** Only opted-in, controlled plain text editors. No global query for inputs,
 * editable documents, pasted credentials or content in third-party pages. */
export function SpokenText({ single, write, rows, ...props }: Props) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const me = useOp("people.me", {});
  const has = useHasAll(["voice.local_status", "voice.hear_local"]);
  const allowed = useMay("voice.hear_local");
  const online = useStatus().state === "online";
  const route = usePlace();
  const editor = useRef<Editor | null>(null);
  const key = useCommands().find((c) => c.id === "voice.field")?.shortcut;
  const local =
    (server.url === window.__CHAUSAR__?.url || server.url === window.location.origin) &&
    /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(server.url).hostname);
  const enabled =
    canRecord &&
    local &&
    has &&
    allowed &&
    online &&
    !props.disabled &&
    !me.error &&
    me.data &&
    ws.state === "active";
  const target = JSON.stringify([
    server.id,
    ws.id,
    me.data?.device_id,
    me.data?.role,
    route.path,
    route.index,
  ]);
  const field = {
    "data-voice-editor": enabled ? "" : undefined,
    ...props,
    ref: (el: Editor | null) => {
      editor.current = el;
    },
    className: enabled ? "pr-9 touch:pr-11" : undefined,
    onChange: (e: { target: Editor }) => write(e.target.value),
    onKeyDown: (e: KeyboardEvent<Editor>) => {
      if (
        enabled &&
        key &&
        !e.nativeEvent.isComposing &&
        !e.defaultPrevented &&
        comboOf(e.nativeEvent) === key
      ) {
        e.preventDefault();
        if (!e.repeat) dictationHere(e.currentTarget)?.click();
        return;
      }
      props.onKeyDown?.(e);
    },
  };
  return (
    <div className="relative">
      {single ? <Input {...field} /> : <Textarea {...field} rows={rows ?? 3} />}
      {enabled && (
        <Dictate
          key={target}
          editor={editor}
          value={props.value}
          write={write}
          shortcut={key}
          single={single}
          maxLength={props.maxLength}
        />
      )}
    </div>
  );
}

type Control = Pick<Props, "value" | "write" | "single" | "maxLength"> & {
  editor: RefObject<Editor | null>;
  shortcut?: string;
};
function Dictate(props: Control) {
  const [dest, set] = useState<Destination>();
  const open = () => {
    const el = props.editor.current;
    if (!el || !dictationHere(el) || recording() || el.value !== props.value) return;
    const label = el.getAttribute("aria-label") || el.labels?.[0]?.textContent?.trim() || "";
    set({
      before: el.value,
      start: el.selectionStart ?? el.value.length,
      end: el.selectionEnd ?? el.value.length,
      label,
    });
  };
  return (
    <>
      <IconButton
        data-voice-field
        size="sm"
        icon={Mic}
        label={t("Dictate into this field")}
        shortcut={props.shortcut}
        className="absolute top-0.5 right-0.5 text-mute"
        onClick={open}
      />
      {dest && <Review {...props} dest={dest} close={() => set(undefined)} />}
    </>
  );
}

function Review({
  dest,
  close,
  editor,
  value,
  write,
  single,
  maxLength,
  shortcut,
}: Control & { dest: Destination; close: () => void }) {
  const { language, setLanguage, settings } = useVoiceInput();
  const status = useOp("voice.local_status", {});
  const model = status.data;
  const canInstall = useMay("content.tool_install");
  const install = useAction("content.tool_install");
  const ready =
    !!model &&
    !status.error &&
    model.listen === "this_computer" &&
    !model.keep &&
    !model.leaves &&
    canHear(model, language);
  const call = useCall();
  const mic = useRef<Ear | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pending = useRef<AbortController | null>(null);
  const [stage, move] = useState<"ready" | "starting" | "hearing" | "writing" | "review">("ready");
  const [level, meter] = useState(0);
  const [error, warn] = useState("");
  const [draft, edit] = useState("");
  const changed = value !== dest.before;
  const text = (single ? draft.replace(/[\r\n]+/g, " ") : draft).trim();
  const next = dest.before.slice(0, dest.start) + text + dest.before.slice(dest.end);
  const tooLong = maxLength !== undefined && next.length > maxLength;
  const live = stage === "starting" || stage === "hearing";
  function stop() {
    clearTimeout(timer.current);
    mic.current?.stop();
    mic.current = null;
    pending.current?.abort();
    pending.current = null;
  }
  useLayoutEffect(() => {
    function cancel() {
      if (!mic.current) return;
      stop();
      move("ready");
      warn(t("Recording stopped. Nothing was inserted."));
    }
    const hide = () => {
      if (document.hidden) cancel();
    };
    window.addEventListener("blur", cancel);
    window.addEventListener("pagehide", cancel);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("pagehide", cancel);
      document.removeEventListener("visibilitychange", hide);
      stop();
    };
  }, []);
  // A change invalidates this take even if the original text later returns.
  const interrupted = changed || !ready;
  useLayoutEffect(() => {
    if (interrupted) stop();
  }, [interrupted]);
  if (interrupted && (live || stage === "writing")) move("ready");
  async function finish() {
    const ear = mic.current;
    if (!ear?.on) return;
    let voice: Blob | undefined;
    ear.onUtterance = (blob) => {
      voice = blob;
    };
    ear.cut();
    stop();
    meter(0);
    if (!voice) {
      warn(t("No speech detected. Try again."));
      return move("ready");
    }
    move("writing");
    const ctl = (pending.current = new AbortController());
    try {
      const audio = await base64(voice);
      if (ctl.signal.aborted) return;
      const result = await call(
        "voice.hear_local",
        { audio, language: listenIn(language), expected_keep: false, expected_listen: "this_computer" },
        ctl.signal,
      );
      if (ctl.signal.aborted) return;
      if (result.text.trim()) {
        edit(result.text.trim());
        move("review");
      } else {
        warn(t("No speech detected. Try again."));
        move("ready");
      }
    } catch {
      if (!ctl.signal.aborted) {
        warn(t("Could not transcribe on this computer. Try again."));
        move("ready");
      }
    } finally {
      if (pending.current === ctl) pending.current = null;
    }
  }
  async function start() {
    if (
      !ready ||
      changed ||
      !dictationHere(editor.current) ||
      pending.current ||
      mic.current ||
      recording() ||
      document.hidden
    )
      return;
    const ear = (mic.current = new Ear());
    warn("");
    meter(0);
    move("starting");
    ear.pause = 120000; // Let the person pause. Finish on Stop or the one minute cap.
    ear.onLevel = meter;
    ear.onEnded = () => {
      if (mic.current !== ear) return;
      stop();
      move("ready");
      warn(t("Microphone disconnected. Choose another input and try again."));
    };
    try {
      await ear.start(settings.deviceId);
      if (mic.current !== ear) return ear.stop();
      move("hearing");
      timer.current = setTimeout(() => {
        if (mic.current === ear) void finish();
      }, 60000);
    } catch (e) {
      if (mic.current !== ear) return;
      stop();
      move("ready");
      warn(inputError(e, settings.deviceId));
    }
  }
  useShortcut(
    shortcut,
    () => void finish(),
    stage === "hearing",
    (e) => !e.repeat,
  );
  function insert() {
    const el = editor.current;
    if (
      !el ||
      !dictationHere(el) ||
      el.value !== dest.before ||
      changed ||
      tooLong ||
      !text ||
      stage !== "review"
    )
      return;
    write(next);
    close();
    const caret = dest.start + text.length;
    requestAnimationFrame(() => {
      if (el.isConnected && el.value === next) el.setSelectionRange(caret, caret);
    });
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      returnTo={editor}
      title={t("Dictate into this field")}
      about={dest.label}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          {!changed &&
            (stage === "review" ? (
              <Button kind="primary" disabled={!text || tooLong} onClick={insert}>
                {dest.start !== dest.end ? t("Replace selection") : t("Insert text")}
              </Button>
            ) : (
              ready && (
                <Button
                  kind="primary"
                  busy={stage === "starting" || stage === "writing"}
                  icon={live ? Square : Mic}
                  onClick={() => void (live ? finish() : start())}
                >
                  {stage === "writing"
                    ? t("Writing it down")
                    : live
                      ? t("Stop and review")
                      : t("Start recording")}
                </Button>
              )
            ))}
        </>
      }
    >
      <div className="space-y-3" data-chat-recording={live ? "" : undefined}>
        <p className="text-sm text-fg2">
          {t("Audio stays on this computer and is discarded after transcription. Review before inserting.")}
        </p>
        {changed ? (
          <p role="alert">{t("The field changed. Close this window and start again.")}</p>
        ) : stage === "review" ? (
          <Field
            label={t("Review transcript")}
            error={tooLong ? t("Shorten the text to fit this field.") : undefined}
          >
            <Textarea autoFocus value={draft} rows={4} onChange={(e) => edit(e.target.value)} />
          </Field>
        ) : !model || status.error ? (
          status.error ? (
            <ErrorNote error={status.error} onRetry={() => void status.refetch()} />
          ) : (
            <Spinner label={t("Loading")} />
          )
        ) : !model.ready ? (
          <>
            {model.missing.map((m) => (
              <div key={m.what} className="space-y-1 text-sm">
                <p>
                  {t(m.what)} {t(m.step)}
                </p>
                {canInstall && m.fix_op === "content.tool_install" && (
                  <Button
                    size="sm"
                    busy={install.isPending}
                    onClick={() =>
                      install.mutate(
                        { name: "model:whisper-base", agree: true },
                        { onSuccess: () => void status.refetch() },
                      )
                    }
                  >
                    {t("Download it ({size})", { size: bytes(m.size_bytes ?? 0) })}
                  </Button>
                )}
              </div>
            ))}
            {install.error && <ErrorNote error={install.error} />}
          </>
        ) : stage === "writing" ? (
          <div role="status" className="flex items-center gap-2">
            <Spinner />
            {t("Writing it down")}
          </div>
        ) : live ? (
          <div className="flex items-center gap-3 rounded-lg bg-accent-soft px-4 py-3">
            <Mic aria-hidden size={18} className="text-accent-text" />
            <span role="status">{stage === "starting" ? t("Starting microphone") : t("Listening")}</span>
            <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface">
              <div className="h-full rounded-full bg-accent" style={{ width: level * 100 + "%" }} />
            </div>
          </div>
        ) : (
          <>
            <DictationLanguage value={language} choose={setLanguage} />
            <p className="text-sm text-mute">
              {ready
                ? t("Speak for up to one minute. Stop to review your words.")
                : t("This speech model supports English only. Choose English or a multilingual model.")}
            </p>
          </>
        )}
        {!changed && error && (
          <p role="alert" className="text-sm text-fail">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
}
