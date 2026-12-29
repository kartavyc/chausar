import { useRef, useState } from "react";
import type { CaptionFormat, ContentProject } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Section, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Download } from "./assets";
import type { Timeline } from "./video-time";
import { MAX_INPUT, stamp } from "./word-sequence";

export function Captions({
  p,
  tl,
  edit,
  saved,
}: {
  saved: (result: ContentProject, version: number) => void;
  p: ContentProject;
  tl: Timeline;
  edit?: (index?: number) => void;
}) {
  const can = useCan();
  const input = useRef<HTMLInputElement>(null);
  const [reading, setReading] = useState(false);
  const [text, setText] = useState("");
  const [sourceVersion, base] = useState(p.version);
  const stale = !!text && sourceVersion !== p.version;
  const [draw, setBurn] = useState<boolean>();
  const burn = draw ?? (tl.captions ? !!tl.captions.burn_in : true);
  const [file, setFile] = useState<{ id: string; text: string; name: string; version: number } | null>(null);
  const bring = useAction("content.captions_import", {
    quiet: true,
    onSuccess: (result, input) => {
      saved(result, input.expected_version!);
      setText("");
      setBurn(undefined);
    },
  });
  const give = useAction("content.captions_export", {
    quiet: true,
    onSuccess: (r, input) =>
      setFile({ id: r.asset.id, text: r.text, name: r.asset.name, version: input.expected_version! }),
  });
  const cues = tl.captions?.cues ?? [];
  // Selecting a local file fills the review field only. Reading or cancelling
  // the picker must never change the project or add an asset.
  async function load(file?: File) {
    if (!file || text || reading || bring.isPending) return;
    setReading(true);
    try {
      if (file.size > MAX_INPUT || !/\.(srt|vtt)$/i.test(file.name)) throw new Error();
      const words = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
      if (!words.trim() || words.includes("\0")) throw new Error();
      base(p.version);
      setBurn(burn);
      setText(words);
      bring.reset();
    } catch {
      toast({ title: t("Choose a UTF-8 SRT or VTT file up to 1 MB."), tone: "trouble" });
    } finally {
      setReading(false);
    }
  }
  return (
    <Section
      title={t("Captions")}
      aside={
        edit && (
          <Button size="sm" onClick={() => edit()}>
            {cues.length ? t("Edit captions") : t("Write captions")}
          </Button>
        )
      }
    >
      {cues.length > 0 ? (
        <>
          <ol className="mb-3 max-h-64 overflow-auto rounded-lg border border-line text-sm">
            {cues.map((q, n) => {
              const item = (
                <>
                  <span className="nums text-xs text-mute">
                    {t("{from} to {to}", { from: stamp(q.start_ms), to: stamp(q.end_ms) })}
                  </span>
                  <span className="min-w-0 whitespace-pre-wrap wrap-anywhere">{q.text}</span>
                </>
              );
              const className = "flex w-full flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-2 text-left";
              return (
                <li key={n} className="border-b border-line last:border-0">
                  {edit ? (
                    <button type="button" className={className + " hover:bg-hover"} onClick={() => edit(n)}>
                      {item}
                    </button>
                  ) : (
                    <div className={className}>{item}</div>
                  )}
                </li>
              );
            })}
          </ol>
          <p className="mb-3 text-sm text-fg2">
            {tl.captions?.burn_in
              ? t("They are drawn into the picture.")
              : t("They go with the video as a file.")}
          </p>
          {can("content.captions_export") && (
            <div className="flex flex-wrap gap-2">
              {(["srt", "vtt"] as CaptionFormat[]).map((f) => (
                <Button
                  key={f}
                  size="sm"
                  busy={give.isPending}
                  onClick={() => give.mutate({ project_id: p.id, expected_version: p.version, format: f })}
                >
                  {t("As an {kind} file", { kind: f.toUpperCase() })}
                </Button>
              ))}
            </div>
          )}
          {file?.version === p.version && (
            <div className="mt-3 flex flex-col gap-1" role="status">
              <p className="text-sm">{t("It is in the library as {name}.", { name: file.name })}</p>
              <div>
                <Download id={file.id} name={file.name} />
              </div>
              <Textarea readOnly value={file.text} aria-label={t("The captions file")} rows={6} />
            </div>
          )}
        </>
      ) : (
        <p className="mb-3 text-sm text-fg2">{t("None yet")}</p>
      )}
      {give.error && <ErrorNote error={give.error} />}
      {p.state !== "archived" && can("content.captions_import") && (
        <form
          className="mt-4 flex max-w-xl flex-col gap-3"
          aria-label={t("Add captions")}
          onSubmit={(e) => {
            e.preventDefault();
            if (!stale && !bring.isPending && text.trim())
              bring.mutate({ project_id: p.id, expected_version: sourceVersion, text, burn_in: burn });
          }}
        >
          <div>
            <input
              hidden
              type="file"
              ref={input}
              accept=".srt,.vtt"
              onChange={(e) => {
                void load(e.currentTarget.files?.[0]);
                e.currentTarget.value = "";
              }}
            />
            <Button
              size="sm"
              busy={reading}
              disabled={!!text || bring.isPending}
              onClick={() => input.current?.click()}
            >
              {t("Choose a caption file")}
            </Button>
          </div>
          <Field
            label={t("Captions as SRT or VTT")}
            hint={t("Bringing in new captions replaces the ones there.")}
          >
            <Textarea
              value={text}
              rows={5}
              disabled={bring.isPending || reading}
              onChange={(e) => {
                if (!text) {
                  base(p.version);
                  setBurn(burn);
                }
                setText(e.target.value);
              }}
            />
          </Field>
          <Checkbox
            label={t("Draw them into the picture")}
            checked={burn}
            disabled={bring.isPending || reading}
            onChange={setBurn}
          />
          {stale && (
            <div role="alert" className="flex flex-col items-start gap-2 text-sm">
              <p>
                {t("Version {n} has changed. Your pasted captions are still here.", { n: sourceVersion })}
              </p>
              <Button
                size="sm"
                onClick={() => {
                  base(p.version);
                  bring.reset();
                }}
              >
                {t("Use these captions on version {n}", { n: p.version })}
              </Button>
            </div>
          )}
          {!stale && bring.error && <ErrorNote error={bring.error} />}
          <div>
            <Button
              type="submit"
              busy={bring.isPending}
              disabled={stale}
              why={!text.trim() && t("Paste the captions first")}
            >
              {t("Add the captions")}
            </Button>
          </div>
        </form>
      )}
    </Section>
  );
}
