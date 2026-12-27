import { Download, FolderOpen, Paintbrush, Upload } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Button, Dialog, Field, Input, prefs, useStore } from "@/kit";
import { decodePalette, tones, validPalette, type Palette } from "@/kit/palette";
import { paletteFiles, scanPalettes, showPalettes } from "@/kit/palette-files";
import { t } from "@/i18n";

function Dot({ color }: { color: string }) {
  return (
    <span
      aria-hidden
      className="size-4 shrink-0 rounded-full border border-line-strong"
      style={{ backgroundColor: color }}
    />
  );
}

export function PaletteSettings() {
  const { palette } = useStore(prefs);
  const { palettes } = useStore(paletteFiles);
  const [open, show] = useState(false);
  const saved = validPalette(palette) ? palette : undefined;
  const now = saved?.id ? palettes.find((x) => x.id === saved.id) : saved;
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="font-medium">{t("Accent colour")}</span>
      <Button icon={Paintbrush} onClick={() => show(true)}>
        {now && <Dot color={now.accent} />}
        <span className="max-w-40 truncate">{now?.name || t("Chausar green")}</span>
      </Button>
      {open && <Editor value={now} missing={!!saved?.id && !now} close={() => show(false)} />}
    </div>
  );
}

function Editor({ value, missing, close }: { value?: Palette; missing: boolean; close: () => void }) {
  const library = useStore(paletteFiles);
  const file = useRef<HTMLInputElement>(null);
  const [choice, select] = useState<Palette | undefined>(value);
  const [error, problem] = useState("");
  const [busy, working] = useState(false);
  const native = library.state === "available";
  const current = choice?.id ? library.palettes.find((x) => x.id === choice.id) : choice;
  const choose = (item?: Palette) => {
    select(item);
    problem("");
  };
  const refresh = () => {
    if (document.visibilityState === "visible") void scanPalettes();
  };
  useEffect(() => {
    if (!native) return;
    refresh();
    const watch = window.setInterval(refresh, 3000);
    return () => window.clearInterval(watch);
  }, [native]);
  const upload = async (f: File) => {
    working(true);
    try {
      const item = f.size <= 65536 ? decodePalette(await f.text()) : undefined;
      if (item) choose(item);
      else problem(t("Choose a JSON palette under 64 KB with a name and a six-digit accent colour."));
    } catch {
      problem(t("The palette file could not be read."));
    } finally {
      working(false);
    }
  };
  const accent = current?.accent || "#2fb67c";
  const name = current?.name ?? t("Chausar green");
  const download = () => {
    const data = JSON.stringify({ name, colors: { accent } }, null, 2);
    const href = URL.createObjectURL(new Blob([data], { type: "application/json" }));
    Object.assign(document.createElement("a"), { href, download: "chausar-accent.json" }).click();
    window.setTimeout(() => URL.revokeObjectURL(href), 10000);
  };
  return (
    <Dialog
      open
      title={t("Accent colour")}
      onOpenChange={(v) => {
        if (!v) close();
      }}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={busy || !!error || (!!choice && !validPalette(current))}
            onClick={() => {
              prefs.set((p) => ({ ...p, palette: current ?? null }));
              close();
            }}
          >
            {t("Apply colour")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <p>
          {t(
            "Preview the buttons and highlights on this device. Chausar keeps its logo and warning colours.",
          )}
        </p>
        <div className="grid grid-cols-2 gap-2">
          {[false, true].map((dark) => (
            <section
              key={String(dark)}
              style={
                {
                  ...tones(accent, dark),
                  backgroundColor: dark ? "#17181a" : "#ffffff",
                  color: dark ? "#eceef0" : "#16181b",
                } as CSSProperties
              }
              className="flex min-w-0 flex-col gap-3 rounded-xl border p-3"
            >
              <span className="font-medium">{dark ? t("Dark") : t("Light")}</span>
              <span className="truncate rounded-md bg-accent-soft px-2 py-1 font-medium text-accent-text">
                {name}
              </span>
              <span className="self-start rounded-md bg-accent px-3 py-1 font-medium text-accent-ink">
                {t("Button preview")}
              </span>
            </section>
          ))}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button disabled={busy} onClick={() => choose()} aria-pressed={!choice}>
            <Dot color="#2fb67c" />
            {t("Chausar green")}
          </Button>
          {library.palettes.map((p) => (
            <Button
              disabled={busy}
              key={p.id}
              onClick={() => choose(p)}
              aria-pressed={choice?.id === p.id}
              title={p.id + ".json"}
            >
              <Dot color={p.accent} />
              <span className="max-w-48 truncate">{p.name}</span>
            </Button>
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <label className="flex items-center gap-2 font-medium">
            <input
              disabled={busy}
              aria-label={t("Choose colour")}
              className="size-8 cursor-pointer rounded-md"
              type="color"
              value={accent}
              onChange={(e) =>
                choose({ name: choice?.name ?? t("My colour"), accent: e.currentTarget.value })
              }
            />
            {accent.toUpperCase()}
          </label>
          <div className="min-w-32 flex-1">
            <Field label={t("Palette name")}>
              <Input
                maxLength={64}
                value={name}
                disabled={busy}
                onChange={(e) => choose({ name: e.target.value, accent })}
              />
            </Field>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <input
            ref={file}
            hidden
            type="file"
            accept=".json"
            aria-label={t("Palette file")}
            onChange={(e) => {
              const f = e.target.files?.[0];
              e.target.value = "";
              if (f) void upload(f);
            }}
          />
          <Button icon={Upload} busy={busy} onClick={() => file.current?.click()}>
            {t("Import palette")}
          </Button>
          <Button icon={Download} disabled={busy || (!!choice && !validPalette(current))} onClick={download}>
            {t("Save JSON")}
          </Button>
          {native && (
            <Button
              icon={FolderOpen}
              onClick={() =>
                void showPalettes().catch(() => problem(t("The themes folder could not be opened.")))
              }
            >
              {t("Themes folder")}
            </Button>
          )}
        </div>
        {native && (
          <p className="text-fg2">
            {t(
              "Save a palette in the themes folder and select it here. Edits to its colour appear automatically. Picking a new colour or name makes a local copy.",
            )}
          </p>
        )}
        {native && !!library.skipped && (
          <p role="status">{t("Skipped {n} invalid files.", { n: library.skipped })}</p>
        )}
        {library.limited && (
          <p>{t("Only the first 32 valid palettes in the first 256 entries are available.")}</p>
        )}
        {(missing || (choice?.id && !current)) && (
          <p role="status">
            {t("The selected file is unavailable. Chausar green is in use until it returns.")}
          </p>
        )}
        {choice && !choice.id && !validPalette(choice) && (
          <p role="alert">{t("Give this palette a short name.")}</p>
        )}
        {error && (
          <p role="alert" className="text-fail">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
}
