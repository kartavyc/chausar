import { MoreAction, type ComposerMore } from "./composer-more";
import { Scan, Undo2 } from "lucide-react";
import {
  type PointerEvent,
  createContext,
  use,
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { screenAccess, ScreenAccess, ScreenHint } from "../settings/media-access";
import { useWorkspace } from "@/engine";
import { canPickScreen } from "@/shell/screen-picker";
import { CommandKey, useCommands } from "@/shell/commands";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, isMac, toast } from "@/kit";

declare global {
  interface Window {
    /** Only the new local window the desktop shortcut opened, never a URL parameter. */
    __CHAUSAR_SCREEN__?: boolean;
  }
}

type Point = { x: number; y: number };
type Mask = { start: Point; end: Point };
type Shell = { core?: { invoke: (name: string) => Promise<ArrayBuffer | number[]> } };
type Destination = { agent: string; server: string };
type AskScreenProps = {
  more?: ComposerMore;
  shortcut: boolean;
  prompt?: boolean;
  disabled: boolean;
  attach: (file: File, question: string) => void;
};

// The dock supplies the destination only while this device can send to it.
export const DockScreenDestination = createContext<Destination | null | undefined>(undefined);

function canReview() {
  return !document.hidden && document.hasFocus();
}

function point(e: PointerEvent<HTMLCanvasElement>): Point {
  const c = e.currentTarget;
  const rect = c.getBoundingClientRect();
  return {
    x: ((e.clientX - rect.left) * c.width) / rect.width,
    y: ((e.clientY - rect.top) * c.height) / rect.height,
  };
}

// The canvas is also the export. Round outwards at native resolution so even
// partially covered edge pixels disappear. Never pass the source file to upload.
function paint(ctx: CanvasRenderingContext2D, image: HTMLImageElement, masks: Mask[]) {
  ctx.drawImage(image, 0, 0);
  ctx.fillStyle = "#000";
  for (const { start: a, end: b } of masks) {
    const x = Math.floor(Math.min(a.x, b.x)),
      y = Math.floor(Math.min(a.y, b.y));
    ctx.fillRect(x, y, Math.ceil(Math.max(a.x, b.x)) - x, Math.ceil(Math.max(a.y, b.y)) - y);
  }
}

export function AskScreen(props: AskScreenProps) {
  const destination = use(DockScreenDestination);
  if (destination === null) return null;
  // Never carry a pending capture or export into a different dock preview.
  return (
    <ScreenSelection
      key={JSON.stringify([destination?.server, destination?.agent])}
      {...props}
      destination={destination}
    />
  );
}

function ScreenSelection({
  more,
  shortcut,
  prompt,
  disabled,
  attach,
  destination,
}: AskScreenProps & { destination?: Destination }) {
  const workspace = useWorkspace();
  const command = useCommands().find((c) => c.id === "chat.screen");
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [help, setHelp] = useState(false);
  const [busy, setBusy] = useState(false);
  const [image, setImage] = useState<HTMLImageElement>();
  const [question, setQuestion] = useState("");
  const [masks, setMasks] = useState<Mask[]>([]);
  const [drag, setDrag] = useState<Mask>();
  const canvas = useRef<HTMLCanvasElement>(null);
  const ticket = useRef(0);
  const reviewing = useRef(false);
  useLayoutEffect(
    () => () => {
      ticket.current++;
    },
    [],
  );
  const draw = useCallback(
    (c: HTMLCanvasElement | null) => {
      canvas.current = c;
      const ctx = c?.getContext("2d", { alpha: false });
      if (ctx && image) paint(ctx, image, drag ? [...masks, drag] : masks);
    },
    [drag, image, masks],
  );

  // The picker itself takes focus. Once it returns, guard the entire review,
  // including the gaps while the image decodes and the canvas exports.
  const discardPreview = useEffectEvent(() => reset());
  useLayoutEffect(() => {
    if (!invoke || !canPickScreen()) return;
    const discard = () => {
      if (reviewing.current) discardPreview();
    };
    const visibility = () => {
      if (document.hidden) discard();
    };
    window.addEventListener("blur", discard);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("blur", discard);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [invoke]);
  useLayoutEffect(() => {
    if (disabled && (busy || image)) discardPreview();
  }, [disabled, busy, image]);

  const loadSelection = useEffectEvent(() => pick(true));
  useEffect(() => {
    if (!shortcut || !invoke || !canPickScreen() || !window.__CHAUSAR_SCREEN__) return;
    // Wait for React to finish mounting before consuming a one-use selection.
    const timer = window.setTimeout(() => {
      if (!window.__CHAUSAR_SCREEN__) return;
      delete window.__CHAUSAR_SCREEN__;
      void loadSelection();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [shortcut, invoke]);

  if (!invoke || !canPickScreen()) return null;
  function reset() {
    reviewing.current = false;
    ticket.current++;
    setBusy(false);
    setHelp(false);
    setImage(undefined);
    setMasks([]);
    setDrag(undefined);
    setQuestion("");
  }
  async function pick(fromShortcut = false) {
    if (!invoke || busy || disabled) return;
    setBusy(true);
    setHelp(false);
    const current = ++ticket.current;
    try {
      const result = await invoke(fromShortcut ? "take_screen_selection" : "select_screen");
      const data = Array.isArray(result) ? new Uint8Array(result).buffer : result;
      if (current !== ticket.current) return;
      if (!data.byteLength) {
        // Escape normally returns an empty selection. Mac permission failures
        // can look the same. Never repeat the capture or assume access failed.
        if (isMac && !fromShortcut && (await screenAccess()) === false && current === ticket.current)
          setHelp(true);
        return;
      }
      if (!canReview()) return;
      reviewing.current = true;
      const url = URL.createObjectURL(new Blob([data], { type: "image/png" }));
      try {
        const img = new Image();
        img.src = url;
        await img.decode();
        if (img.naturalWidth * img.naturalHeight > 16_000_000) throw new Error();
        if (current === ticket.current) {
          if (canReview()) setImage(img);
          else reset();
        }
      } finally {
        URL.revokeObjectURL(url);
      }
    } catch {
      if (current === ticket.current) {
        // An expired handoff has no pixels. A decode failure needs a smaller
        // selection, even when the request started outside this window.
        if (fromShortcut && !reviewing.current) toast(t("This selection expired. Select the area again."));
        else setHelp(true);
        reviewing.current = false;
      }
    } finally {
      if (current === ticket.current) setBusy(false);
    }
  }
  async function flatten() {
    const c = canvas.current;
    if (!c || !image || disabled || busy || drag) return;
    if (!canReview()) return reset();
    const current = ticket.current;
    setBusy(true);
    try {
      if (!c.getContext("2d")) throw new Error();
      const blob = await new Promise<Blob | null>((resolve) => c.toBlob(resolve, "image/png"));
      if (current !== ticket.current) return;
      if (!canReview()) return reset();
      if (!blob?.size) throw new Error();
      // Re-encoding discards capture metadata as well as the hidden pixels.
      attach(new File([blob], "Screen selection.png", { type: "image/png" }), question.trim());
      reset();
    } catch {
      if (current === ticket.current) {
        setBusy(false);
        toast(t("Could not prepare this image. Select a smaller area."));
      }
    }
  }
  return (
    <>
      {/* The compact agent window doesn't mount the main desk's shortcuts. */}
      {command && new URLSearchParams(location.search).get("compact") === "1" && (
        <CommandKey command={command} />
      )}
      {prompt ? (
        <Button data-screen-selection="" icon={Scan} disabled={disabled || busy} onClick={() => void pick()}>
          {t("Select an area")}
        </Button>
      ) : more ? (
        <>
          <MoreAction
            more={more}
            slot="screen"
            icon={Scan}
            label={t("Ask about screen")}
            disabled={disabled || busy}
            shortcut={command?.shortcut}
            onSelect={() => void pick()}
          />
          {/* The rebindable screen shortcut targets only the focused editor, even with More closed. */}
          <button
            type="button"
            hidden
            data-screen-selection=""
            disabled={disabled || busy}
            onClick={() => void pick()}
          >
            {t("Ask about screen")}
          </button>
        </>
      ) : (
        <IconButton
          data-screen-selection=""
          icon={Scan}
          shortcut={command?.shortcut}
          label={t("Ask about screen")}
          disabled={disabled || busy}
          onClick={() => void pick()}
        />
      )}
      {help && (
        <Dialog
          open
          title={t("Ask about screen")}
          about={
            isMac
              ? t("Could not select that area. Check Mac screen recording access or try a smaller area.")
              : t("Unlock this computer and drag over a smaller area on one screen.")
          }
          onOpenChange={(open) => {
            if (!open) reset();
          }}
          actions={
            <>
              <Button kind="ghost" onClick={reset}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" disabled={busy || disabled} onClick={() => void pick()}>
                {t("Select an area again")}
              </Button>
            </>
          }
        >
          <ScreenAccess shortcut={command?.shortcut} />
        </Dialog>
      )}
      {image && (
        <Dialog
          open
          width="lg"
          title={t("Ask about screen")}
          about={
            <>
              <span className="block break-words font-medium">
                {t("Workspace: {name}", { name: workspace.name })}
              </span>
              {destination && (
                <>
                  <span className="block break-words font-medium">
                    {t("Agent: {name}", { name: destination.agent })}
                  </span>
                  <span className="block break-words font-medium">
                    {t("Server: {name}", { name: destination.server })}
                  </span>
                </>
              )}
              <span className="block">{t("Switching windows discards this selection and question.")}</span>
              {t(
                "Drag over private details to cover them. Only the edited image goes to your workspace when you send.",
              )}
            </>
          }
          onOpenChange={(open) => {
            if (!open) reset();
          }}
          actions={
            <>
              <Button onClick={reset}>{t("Discard")}</Button>
              <Button kind="primary" busy={busy} disabled={!!drag || disabled} onClick={flatten}>
                {t("Add to message")}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-3">
            <canvas
              ref={draw}
              width={image.naturalWidth}
              height={image.naturalHeight}
              className="mx-auto block h-auto max-h-[38vh] w-auto max-w-full shrink-0 cursor-crosshair touch-none select-none"
              aria-label={t("Screen selection")}
              onPointerDown={(e) => {
                if (!e.isPrimary || busy || e.button !== 0) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                setDrag({ start: point(e), end: point(e) });
              }}
              onPointerMove={(e) => {
                if (e.currentTarget.hasPointerCapture(e.pointerId) && drag)
                  setDrag({ ...drag, end: point(e) });
              }}
              onPointerUp={(e) => {
                if (!drag || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
                const end = point(e);
                if (drag.start.x !== end.x && drag.start.y !== end.y)
                  setMasks([...masks, { start: drag.start, end }]);
                setDrag(undefined);
              }}
              onLostPointerCapture={() => setDrag(undefined)}
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <ScreenHint shortcut={command?.shortcut} />
              <Button
                size="sm"
                icon={Undo2}
                disabled={!masks.length || busy}
                onClick={() => setMasks(masks.slice(0, -1))}
              >
                {t("Undo cover")}
              </Button>
            </div>
            <label className="flex flex-col gap-1 text-sm">
              {t("Add a question")}
              <textarea
                rows={2}
                className="rounded-md border border-field bg-surface p-2 text-base"
                value={question}
                onChange={(e) => setQuestion(e.target.value)}
                disabled={busy}
              />
            </label>
          </div>
        </Dialog>
      )}
    </>
  );
}
