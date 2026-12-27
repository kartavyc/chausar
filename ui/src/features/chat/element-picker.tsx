import { MousePointer2, X } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, isMac } from "@/kit";

declare global {
  interface Window {
    __CHAUSAR_ELEMENT_PICKER__?: boolean;
  }
}

const roles = {
  text: "Text",
  heading: "Heading",
  link: "Link",
  image: "Image",
  cell: "Cell",
  row: "Row",
  button: "Button",
  checkbox: "Checkbox",
  radio: "Radio button",
  menu: "Menu",
  slider: "Slider",
} as const;

type Result =
  | { status: "picked"; app: string; role: keyof typeof roles; text: string; context: string }
  | { status: "cancelled" | "private" | "permission" | "unavailable" };

export function readElement(value: unknown): Result {
  if (value === null || typeof value !== "object") return { status: "unavailable" };
  const { status, app, role, text, context } = value as Record<string, unknown>;
  if (status === "cancelled" || status === "private" || status === "permission") return { status };
  const line = (v: unknown, max: number): v is string =>
    typeof v === "string" && v.length <= max && !/[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/u.test(v);
  if (
    status !== "picked" ||
    !line(app, 80) ||
    !app.trim() ||
    typeof role !== "string" ||
    !Object.hasOwn(roles, role) ||
    !line(text, 240) ||
    !text.trim() ||
    !line(context, 160)
  )
    return { status: "unavailable" };
  return { status, app, role: role as keyof typeof roles, text, context };
}

/** The same lines are displayed in the composer and attached as an outside quote. */
export function quoteElement(text: string, lines: string[]) {
  const quote = lines.map((line) => "> " + line).join("\n");
  return [text.trim(), quote].filter(Boolean).join("\n\n");
}

export function ElementPreview({
  lines,
  remove,
  disabled,
}: {
  lines: string[];
  remove: () => void;
  disabled: boolean;
}) {
  return (
    <div className="flex items-start gap-2 border-b border-line px-3 pb-2 pt-2 text-sm">
      <div className="min-w-0 flex-1 wrap-anywhere">
        <p className="font-medium">{t("Attached Mac element")}</p>
        {lines.map((line, index) => (
          <p key={index} className="whitespace-pre-wrap text-fg2">
            {line}
          </p>
        ))}
      </div>
      <IconButton size="sm" icon={X} label={t("Remove Mac element")} disabled={disabled} onClick={remove} />
    </div>
  );
}

type Shell = { core?: { invoke: (name: string) => Promise<unknown> } };

export function ElementPicker({
  disabled,
  attach,
}: {
  disabled: boolean;
  attach: (lines: string[]) => void;
}) {
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [open, setOpen] = useState(false);
  const [result, setResult] = useState<Result>();
  const pending = useRef(false);
  const ticket = useRef(0);
  const [busy, setBusy] = useState(false);
  useLayoutEffect(
    () => () => {
      ticket.current++;
    },
    [],
  );

  if (!invoke || !isMac || !window.__CHAUSAR_ELEMENT_PICKER__) return null;

  const close = () => {
    if (pending.current) return;
    setOpen(false);
    setResult(undefined);
  };
  async function choose() {
    if (!invoke || pending.current || disabled) return;
    pending.current = true;
    setBusy(true);
    setResult(undefined);
    const current = ++ticket.current;
    const next = readElement(await invoke("pick_element").catch(() => undefined));
    if (current !== ticket.current) return;
    pending.current = false;
    setBusy(false);
    if (next.status === "cancelled") close();
    else setResult(next);
  }

  const lines =
    result?.status === "picked"
      ? [
          t("App: {name}", { name: result.app }),
          t("Role: {name}", { name: t(roles[result.role]) }),
          t("Element text: {text}", { text: result.text }),
          ...(result.context ? [t("Nearby text: {text}", { text: result.context })] : []),
        ]
      : undefined;
  const title = t("Pick a Mac element");
  return (
    <>
      <IconButton icon={MousePointer2} label={title} disabled={disabled} onClick={() => setOpen(true)} />
      {open && (
        <Dialog
          open
          title={title}
          about={
            lines
              ? t("These words will go with your message when you send it.")
              : t("Click an element in a supported Mac app, such as Finder or TextEdit. Press Esc to cancel.")
          }
          onOpenChange={(next) => {
            if (!next) close();
          }}
          actions={
            <>
              <Button onClick={close} disabled={busy}>
                {t("Discard")}
              </Button>
              {lines ? (
                <Button
                  kind="primary"
                  disabled={disabled}
                  onClick={() => {
                    attach(lines);
                    close();
                  }}
                >
                  {t("Add to message")}
                </Button>
              ) : (
                <Button kind="primary" disabled={disabled || busy} busy={busy} onClick={() => void choose()}>
                  {t("Choose element")}
                </Button>
              )}
            </>
          }
        >
          {lines ? (
            <blockquote className="space-y-1 break-words whitespace-pre-wrap text-sm">
              {lines.map((line, index) => (
                <p key={index}>{line}</p>
              ))}
            </blockquote>
          ) : result ? (
            <p role="status" className="text-sm">
              {result.status === "private"
                ? t("This surface may be private or protected. Nothing was attached.")
                : result.status === "permission"
                  ? t("Mac Accessibility access is needed to read an element.")
                  : t("Could not read an element here. Choose a visible control or a short piece of text.")}
            </p>
          ) : null}
        </Dialog>
      )}
    </>
  );
}
