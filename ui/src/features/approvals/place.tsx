/** The page and the control an agent wants to press, as they were when it asked. */
import { useEffect, useState } from "react";
import type { Approval } from "@/contracts";
import { useCall, useFileUrl, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { clock } from "@/kit/format";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { asRecord } from "./payload";

export function Place({ approval: a, changed }: { approval: Approval; changed?: boolean }) {
  const { picture_file: picture, tab } = asRecord(a.input);
  const { place } = a.facts;
  const owner = useOwner();
  const browser = owner && ["browser.send", "browser.publish", "browser.pay"].includes(a.tool);
  const preview = typeof picture === "string" && picture.startsWith("preview_");
  // Only older requests have a file. A private reference must never go to Files.
  const file = browser && !changed && typeof picture === "string" && !preview ? picture : null;
  const { url } = useFileUrl(file);
  const review = browser && a.state === "pending" && typeof tab === "string";
  const said = !place || a.summary === place;
  if (said && !url && !review) return null;
  return (
    <div className="mb-3 flex flex-col gap-1.5">
      {!said && <p className="font-medium wrap-anywhere">{place}</p>}
      {review && changed && (
        <p className="text-sm text-fg2">{t("The page changed. Check the current tab before deciding.")}</p>
      )}
      {review && !changed && preview && (
        <PrivatePicture key={JSON.stringify([a.id, a.facts.bound])} id={a.id} />
      )}
      {!changed && file && url && (
        <button
          type="button"
          className="self-start overflow-hidden rounded-md border border-line"
          aria-label={t("Open the picture of the page")}
          onClick={() => openPanel("file", file)}
        >
          <img
            src={url}
            alt={t("The page, with what would be pressed marked")}
            className="max-h-64 max-w-full object-contain"
          />
        </button>
      )}
      {review && (
        <Button className="self-start" size="sm" onClick={() => openPanel("browser-tab", tab)}>
          {t("Check the current tab")}
        </Button>
      )}
    </div>
  );
}

/** Keep the image only while this owner is looking. It never enters the shared query cache. */
function PrivatePicture({ id }: { id: string }) {
  const call = useCall();
  const available = useHas("browser.approval_picture");
  const [picture, set] = useState<{ url: string; until: number } | null>();
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!available) return;
    const controller = new AbortController();
    let timer: number | undefined;
    const start = Date.now();
    call("browser.approval_picture", { id }, controller.signal).then(
      (result) => {
        if (controller.signal.aborted) return;
        const until = start + (result?.remaining_ms ?? 0);
        if (!result || until <= Date.now()) return set(null);
        set({ url: "data:image/png;base64," + result.png, until });
        timer = window.setTimeout(() => set(null), until - Date.now());
      },
      () => {
        if (!controller.signal.aborted) set(null);
      },
    );
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [call, id, available]);

  if (!available || picture === null)
    return (
      <p className="text-sm text-fg2">
        {t("The private preview is unavailable. Check the tab or decline this request.")}
      </p>
    );
  if (!picture) return null;
  const note = t("Private preview until {time}", { time: clock(picture.until) });
  const alt = t("The page, with what would be pressed marked");
  return (
    <>
      <button
        type="button"
        className="self-start overflow-hidden rounded-md border border-line"
        aria-label={t("Open the picture of the page")}
        onClick={() => setOpen(true)}
      >
        <img src={picture.url} alt={alt} className="max-h-64 max-w-full object-contain" />
      </button>
      <p className="text-sm text-fg2">{note}</p>
      {open && (
        <Dialog open onOpenChange={setOpen} title={note} width="lg">
          <img src={picture.url} alt={alt} className="w-full" />
        </Dialog>
      )}
    </>
  );
}
