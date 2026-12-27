import { useState } from "react";
import { FileText, AudioLines } from "lucide-react";
import type { Asset, Cue } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Textarea, bytes } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { MAX_INPUT, readSpeech, validSpeech } from "./word-sequence";

/** Only the local engine sees the media. Transcribe without a project id to keep it a proposal. */
export function SpeechSource({
  asset,
  accept,
  raw,
  paste,
}: {
  asset: Asset;
  accept: (lines: Cue[]) => void;
  raw: string;
  paste: (v: string) => void;
}) {
  const can = useCan();
  const owner = useOwner();
  // Both checks verify a large model on disk. Ask for download details only if setup is missing.
  const caps = useOp(
    "content.capabilities",
    {},
    { enabled: can("content.transcribe") && can("content.capabilities") && asset.meta.has_audio !== false },
  );
  const ready = caps.data?.items.find((c) => c.id === "captions_local")?.ready;
  const tools = useOp("content.tools", {}, { enabled: ready === false && can("content.tools") });
  const model = tools.data?.find((m) => m.name === "model:whisper-base");
  const install = useAction("content.tool_install", { quiet: true });
  const [problem, show] = useState("");
  const read = useAction("content.transcribe", { quiet: true });
  const duration = asset.duration_ms ?? 0;
  const invalid = t(
    "Check the times. Each line must fit this video, follow the previous line and have its own words.",
  );
  const text = (
    <div className="space-y-2">
      <Field
        label={t("Captions as SRT or VTT")}
        hint={t("Use the original timing. For Hindi, paste captions instead of transcribing.")}
      >
        <Textarea
          rows={4}
          className="nums"
          value={raw}
          placeholder={"00:00:01,000 --> 00:00:03,000"}
          onChange={(e) => {
            paste(e.target.value);
            show("");
          }}
        />
      </Field>
      <Button
        icon={FileText}
        size="sm"
        busy={read.isPending}
        why={!raw.trim() && t("Paste the captions first")}
        onClick={() => {
          if (raw.length > MAX_INPUT) {
            show(t("Use up to one million characters."));
            return;
          }
          const lines = readSpeech(raw, duration);
          if (lines) accept(lines);
          else show(invalid);
        }}
      >
        {t("Read captions")}
      </Button>
      {problem && (
        <p role="alert" className="text-sm text-fail">
          {problem}
        </p>
      )}
    </div>
  );
  if (!can("content.transcribe") || asset.meta.has_audio === false) return text;
  return (
    <div className="space-y-4">
      <div className="space-y-2 rounded-lg bg-inner p-3 text-sm">
        <div className="flex items-center gap-2 font-medium">
          <AudioLines size={16} aria-hidden />
          {t("Write down the speech")}
        </div>
        <p className="text-fg2">
          {t("Runs on the computer hosting this workspace. No audio goes to an AI service.")}
        </p>
        {model && !model.installed ? (
          <>
            <p className="text-xs text-fg2">
              {t("Whisper Base from Hugging Face · {size} · MIT licence", {
                size: bytes(model.size_bytes ?? 148000000),
              })}
            </p>
            {owner && can("content.tool_install") && model.installable ? (
              <Button
                size="sm"
                busy={install.isPending}
                onClick={() =>
                  install.mutate(
                    { name: model.name, agree: true },
                    {
                      onSuccess: () => {
                        void tools.refetch();
                        void caps.refetch();
                      },
                    },
                  )
                }
              >
                {t("Download speech model")}
              </Button>
            ) : (
              <p>{t("Ask the owner to add the speech model or paste captions below.")}</p>
            )}
            {install.error && <ErrorNote error={install.error} />}
          </>
        ) : ready === false && !tools.isPending ? (
          <p>{t("Local speech needs Whisper on the host. You can paste captions below.")}</p>
        ) : (
          <Button
            size="sm"
            disabled={caps.isFetching || tools.isFetching}
            busy={read.isPending}
            onClick={() => {
              show("");
              read.mutate(
                { asset_id: asset.id, engine: "local" },
                {
                  onSuccess: ({ cues }) => {
                    if (validSpeech(cues, duration)) accept(cues);
                    else
                      show(
                        cues.length
                          ? invalid
                          : t("No speech found. Try another recording or paste captions."),
                      );
                  },
                },
              );
            }}
          >
            {read.isPending ? t("Listening to the recording") : t("Transcribe locally")}
          </Button>
        )}
        {read.error && <ErrorNote error={read.error} />}
      </div>
      {text}
    </div>
  );
}
