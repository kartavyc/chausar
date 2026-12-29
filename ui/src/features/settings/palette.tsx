import { Download, FolderOpen, Paintbrush, RotateCcw, Upload } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Button, Dialog, Field, IconButton, Input, Segmented, prefs, useStore } from "@/kit";
import {
  decodePalette,
  encodePalette,
  optionalColors,
  paletteColors,
  tones,
  validColor,
  validPalette,
  type Palette,
} from "@/kit/palette";
import { colorsFor } from "@/kit/appearance";
import { chooseColors } from "@/kit/prefs";
import { paletteFiles, scanPalettes, showPalettes } from "@/kit/palette-files";
import { t } from "@/i18n";
import { SettingTarget } from "./target";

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
  const { palette, bubbleStyle, chatBackground, logoColor } = colorsFor(useStore(prefs));
  const { palettes } = useStore(paletteFiles);
  const [open, show] = useState(false);
  const saved = validPalette(palette) ? palette : undefined;
  const now = saved?.id ? palettes.find((x) => x.id === saved.id) : saved;
  const custom = validColor(chatBackground);
  return (
    <div className="flex flex-col gap-5">
      <SettingTarget name="accent">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Theme colours")}</span>
          <Button icon={Paintbrush} onClick={() => show(true)}>
            {now && <Dot color={now.accent} />}
            <span className="max-w-40 truncate">{now?.name || t("Chausar green")}</span>
          </Button>
          {open && <Editor value={saved} close={() => show(false)} />}
        </div>
      </SettingTarget>
      <SettingTarget name="logo-colour" className="flex flex-wrap items-center justify-between gap-2">
        <label htmlFor="logo-colour" className="font-medium">
          {t("Logo colour")}
        </label>
        <div className="flex items-center gap-2">
          <input
            id="logo-colour"
            type="color"
            className="size-8 cursor-pointer rounded-md"
            value={validColor(logoColor) ? logoColor : "#2fb67c"}
            onChange={(e) => chooseColors({ logoColor: e.currentTarget.value })}
          />
          {validColor(logoColor) ? (
            <Button size="sm" onClick={() => chooseColors({ logoColor: null })}>
              {t("Use brand colour")}
            </Button>
          ) : (
            <span className="text-sm text-fg2">{t("Using brand colour")}</span>
          )}
        </div>
      </SettingTarget>
      <SettingTarget name="bubble-style">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Bubble style")}</span>
          <Segmented
            label={t("Bubble style")}
            value={bubbleStyle === "outline" || bubbleStyle === "plain" ? bubbleStyle : "filled"}
            onChange={(style) => chooseColors({ bubbleStyle: style })}
            options={[
              { value: "filled", label: t("Filled") },
              { value: "outline", label: t("Outline") },
              { value: "plain", label: t("Plain text") },
            ]}
          />
        </div>
      </SettingTarget>
      <SettingTarget name="chat-background">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Chat background")}</span>
          <div className="flex items-center gap-2">
            <input
              type="color"
              aria-label={t("Chat background")}
              className="size-8 cursor-pointer rounded-md"
              value={custom ? chatBackground : (now?.chatBackground ?? now?.background ?? "#fbfbfa")}
              onChange={(e) => chooseColors({ chatBackground: e.currentTarget.value })}
            />
            {custom ? (
              <Button size="sm" onClick={() => chooseColors({ chatBackground: null })}>
                {t("Use theme background")}
              </Button>
            ) : (
              <span className="text-sm text-fg2">{t("Using theme background")}</span>
            )}
          </div>
        </div>
      </SettingTarget>
    </div>
  );
}

function Editor({ value, close }: { value?: Palette; close: () => void }) {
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
      else
        problem(
          t("Choose a JSON file up to 64 KB with a name and an accent. Use six-digit colours like #3366ff."),
        );
    } catch {
      problem(t("The palette file could not be read."));
    } finally {
      working(false);
    }
  };
  const accent = current?.accent || "#2fb67c";
  const name = current?.name ?? t("Chausar green");
  const draft = current ?? { name, accent };
  const edit = (change: Partial<Palette>) =>
    choose({ name: current?.name ?? t("My colour"), ...paletteColors(draft), ...change });
  const labels = {
    surface: t("Surface colour"),
    background: t("Page background"),
    text: t("Text colour"),
    chat: t("Your message colour"),
    chatBackground: t("Theme chat background"),
  };
  const light = tones(draft, false);
  const dark = tones(draft, true);
  const fallback = {
    surface: light["--surface"],
    background: light["--bg"],
    text: light["--fg"],
    chat: light["--chat"],
    chatBackground: light["--chat-background"],
  };
  const disabled = busy || !!error || (!!choice && !validPalette(current));
  const download = () => {
    const data = encodePalette(draft);
    const href = URL.createObjectURL(new Blob([data], { type: "application/json" }));
    Object.assign(document.createElement("a"), { href, download: "chausar-theme.json" }).click();
    window.setTimeout(() => URL.revokeObjectURL(href), 10000);
  };
  return (
    <Dialog
      open
      title={t("Accent colour and theme")}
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
            disabled={disabled}
            onClick={() => {
              chooseColors({ palette: current ?? null });
              close();
            }}
          >
            {t("Apply colours")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <p>
          {t(
            "Chausar adjusts colours for readability in light and dark mode. Warning colours stay the same.",
          )}
        </p>
        <div className="grid grid-cols-2 gap-2">
          {[light, dark].map((theme) => (
            <section
              key={theme === dark ? "dark" : "light"}
              style={theme as CSSProperties}
              className="min-w-0 rounded-xl border bg-bg p-2 text-fg"
            >
              <div className="rounded-md bg-surface px-2 py-1 font-medium">
                {theme === dark ? t("Dark") : t("Light")}
              </div>
              <div className="my-2 rounded-md p-2" style={{ backgroundColor: "var(--chat-background)" }}>
                <div
                  className="ml-auto w-fit max-w-full truncate rounded-xl rounded-br-sm px-2 py-1"
                  style={{ backgroundColor: "var(--chat)" }}
                >
                  {name}
                </div>
              </div>
              <span className="inline-block rounded-md bg-accent px-2 py-1 font-medium text-accent-ink">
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
          <Button icon={Download} disabled={disabled} onClick={download}>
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
        {error && (
          <p role="alert" className="text-fail">
            {error}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-3">
          <label className="flex items-center gap-2 font-medium">
            <input
              disabled={busy}
              aria-label={t("Choose colour")}
              className="size-8 cursor-pointer rounded-md"
              type="color"
              value={accent}
              onChange={(e) => edit({ accent: e.currentTarget.value })}
            />
            {accent.toUpperCase()}
          </label>
          <div className="min-w-32 flex-1">
            <Field label={t("Palette name")}>
              <Input
                maxLength={64}
                value={name}
                disabled={busy}
                onChange={(e) => edit({ name: e.target.value })}
              />
            </Field>
          </div>
        </div>
        <div className="grid gap-2 sm:grid-cols-2">
          {optionalColors.map((key) => (
            <div className="flex items-center gap-1" key={key}>
              <label className="flex min-w-0 flex-1 items-center gap-2">
                <input
                  type="color"
                  className="size-8 shrink-0 cursor-pointer rounded-md"
                  disabled={busy}
                  value={draft[key] ?? fallback[key]}
                  onChange={(e) => edit({ [key]: e.currentTarget.value })}
                />
                {labels[key]}
              </label>
              {draft[key] && (
                <IconButton
                  icon={RotateCcw}
                  size="sm"
                  label={t("Reset {colour}", { colour: labels[key] })}
                  disabled={busy}
                  onClick={() => edit({ [key]: undefined })}
                />
              )}
            </div>
          ))}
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
        {choice?.id && !current && (
          <p role="status">
            {t("The selected file is unavailable. Chausar green is in use until it returns.")}
          </p>
        )}
        {choice && !choice.id && !validPalette(choice) && (
          <p role="alert">{t("Give this palette a short name.")}</p>
        )}
      </div>
    </Dialog>
  );
}
