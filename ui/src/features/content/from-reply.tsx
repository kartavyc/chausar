/** A reply becomes an editable project only after a review. No change to the
 * Studio idea, pending messages, original chat or publishing calendar. */
import { useEffect, useRef, useState } from "react";
import type { Message } from "@/contracts";
import { asError, type EngineError, useCall, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Segmented, Spinner, Textarea } from "@/kit";
import { go } from "@/shell/router";
import { formats } from "./starts";
import { replyWords } from "./reply-words";
import { selectedPoster, type PosterLink } from "../chat/business-data";

const HEAD = 96;
const LINE = 160;
const short = (s: string | undefined, limit: number) => (s && s.length <= limit ? s : "");

export default function FromReply({
  message,
  onClose,
  poster,
}: {
  message: Message;
  onClose: () => void;
  poster?: PosterLink;
}) {
  function copy(m: Message) {
    if (!poster) return replyWords(m);
    const p = selectedPoster(m, poster);
    return p ? [p.headline, p.subline].filter(Boolean).join("\n") : "";
  }
  const [initial] = useState(() => poster && selectedPoster(message, poster));
  const ws = useWorkspace();
  const call = useCall();
  const [source] = useState(() => copy(message));
  const [first] = source.split("\n", 1);
  const [headline, title] = useState(short(first, HEAD));
  const [subline, line] = useState(initial?.subline ?? "");
  const [selection, pick] = useState("");
  const [template, layout] = useState<string>(initial?.template ?? "horizon");
  const [preset, resize] = useState("instagram_portrait");
  const [preview, render] = useState<{ key: string; url?: string; error?: EngineError }>();
  const [attempt, retry] = useState(0);
  const [error, fail] = useState<EngineError>();
  const [saving, store] = useState(false);
  const [different, warn] = useState(false);
  const [saved, done] = useState<string>();
  const busy = useRef(false);
  const current = useRef<AbortController | null>(null);
  useEffect(
    () => () => {
      current.current?.abort();
    },
    [call],
  );
  const same = message.workspace_id === ws.id && !!source && source === copy(message);
  const slots = { headline: headline.trim(), subline: subline.trim() };
  const body = { template, preset, slots };
  const key = same && slots.headline ? JSON.stringify(body) : "";
  const frame = preview?.key === key ? preview : undefined;
  // useCall bypasses both query and mutation caches. Superseded images are
  // never offered as the preview of a newly edited headline or layout.
  useEffect(() => {
    if (!key) return;
    const ctl = new AbortController();
    const tick = window.setTimeout(() => {
      call("content.design_preview", { body: JSON.parse(key), max_edge: 640 }, ctl.signal).then(
        (image) => {
          if (!ctl.signal.aborted) render({ key, url: "data:image/png;base64," + image.png_base64 });
        },
        (e) => {
          if (!ctl.signal.aborted) render({ key, error: asError(e) });
        },
      );
    }, 160);
    return () => {
      clearTimeout(tick);
      ctl.abort();
    };
  }, [key, call, attempt]);
  const save = async () => {
    if (busy.current || !frame?.url || !same || saved || different || error?.code === "uncertain") return;
    busy.current = true;
    store(true);
    fail(undefined);
    const ctl = new AbortController();
    current.current = ctl;
    try {
      const latest = await call("messages.get", { id: message.id }, ctl.signal);
      const me = await call("people.me", {}, ctl.signal);
      if (ctl.signal.aborted) return;
      if (
        me.role !== "owner" ||
        latest.workspace_id !== ws.id ||
        latest.conversation_id !== message.conversation_id ||
        latest.id !== message.id ||
        copy(latest) !== source
      ) {
        warn(true);
        return;
      }
      const project = await call("content.design_from_template", body);
      if (!ctl.signal.aborted) done(project.id);
    } catch (e) {
      if (!ctl.signal.aborted) fail(asError(e));
    } finally {
      busy.current = false;
      store(false);
    }
  };
  const invalid = different || !same;
  const uncertain = error?.code === "uncertain";
  const leave = () => {
    if (!busy.current) onClose();
  };
  return (
    <Dialog
      open
      onOpenChange={(v) => !v && leave()}
      title={saved ? t("Draft saved") : t("Use in a post")}
      width="lg"
      about={
        saved
          ? t("Your design is in Projects. Nothing was posted.")
          : t(
              "Only the headline and supporting line go into the design. Everyone with access to {name} can open it after you save.",
              { name: ws.name },
            )
      }
      actions={
        <>
          <Button kind="ghost" disabled={saving} onClick={leave}>
            {saved ? t("Back to chat") : t("Cancel")}
          </Button>
          {saved || uncertain ? (
            <Button
              kind="primary"
              onClick={() => {
                onClose();
                go(saved ? "/content/projects/" + saved : "/content?view=projects");
              }}
            >
              {saved ? t("Open design") : t("Check Projects")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={saving}
              disabled={invalid || !frame?.url}
              onClick={() => void save()}
            >
              {t("Save to Projects")}
            </Button>
          )}
        </>
      }
    >
      {invalid ? (
        <p role="alert">{t("The original reply is unavailable or has changed. Open the reply again.")}</p>
      ) : (
        <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.15fr)] sm:gap-6">
          <div className="flex h-36 items-center justify-center rounded-lg bg-inner p-3 sm:h-auto sm:min-h-80">
            {frame?.url ? (
              <img
                alt={t("Design preview")}
                className="max-h-full max-w-full object-contain shadow-md sm:max-h-80"
                src={frame.url}
              />
            ) : frame?.error ? (
              <ErrorNote error={frame.error} onRetry={() => retry((n) => n + 1)} />
            ) : key ? (
              <Spinner label={t("Updating preview")} />
            ) : (
              <p className="text-sm text-fg2">{t("Choose a short headline to preview the design.")}</p>
            )}
          </div>
          {saved ? (
            <div className="self-center">
              <p className="text-lg font-medium wrap-anywhere">{slots.headline}</p>
              <p className="wrap-anywhere text-fg2">{slots.subline}</p>
            </div>
          ) : (
            <fieldset disabled={saving || uncertain} className="min-w-0 space-y-2">
              <Field label={t("Words from the reply")}>
                <Textarea
                  rows={2}
                  maxRows={2}
                  readOnly
                  value={source}
                  onSelect={(e) => {
                    const el = e.currentTarget;
                    pick(source.slice(el.selectionStart, el.selectionEnd).replace(/\s+/g, " ").trim());
                  }}
                />
              </Field>
              <div className="flex min-h-7 flex-wrap items-center gap-2 text-sm text-fg2">
                {!selection ? (
                  t("Select words above or edit the lines below.")
                ) : selection.length > LINE ? (
                  t("Choose a shorter selection.")
                ) : (
                  <>
                    <Button size="sm" disabled={selection.length > HEAD} onClick={() => title(selection)}>
                      {t("Use as headline")}
                    </Button>
                    <Button size="sm" onClick={() => line(selection)}>
                      {t("Use below it")}
                    </Button>
                  </>
                )}
              </div>
              <Field label={t("Headline")}>
                <Input value={headline} maxLength={HEAD} onChange={(e) => title(e.target.value)} />
              </Field>
              <Field label={t("Line under it")} optional>
                <Input value={subline} maxLength={LINE} onChange={(e) => line(e.target.value)} />
              </Field>
              <Field label={t("Post style")}>
                <Segmented
                  label={t("Post style")}
                  value={template}
                  onChange={layout}
                  options={[
                    { value: "horizon", label: t("Horizon") },
                    { value: "orbit", label: t("Orbit") },
                    { value: "bloom", label: t("Bloom") },
                  ]}
                />
              </Field>
              <Field label={t("Size")}>
                <Segmented
                  label={t("Size")}
                  value={preset}
                  onChange={resize}
                  options={formats()}
                  className="h-auto! min-h-8 max-w-full flex-wrap [&_button]:px-2"
                />
              </Field>
              {error && <ErrorNote error={error} />}
            </fieldset>
          )}
        </div>
      )}
    </Dialog>
  );
}
