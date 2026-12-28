import { useEffect, useRef, useState } from "react";
import type { Done } from "@/contracts";
import { asError, type EngineError, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Time } from "@/kit";

export type OwnerAccessReview = {
  revision: string;
  devices: {
    id: string;
    name: string;
    platform: string | null;
    created_at: number;
    last_seen_at: number | null;
  }[];
  invites: { id: string; name: string | null; expires_at: number }[];
};

type OwnerAccessOperations = {
  "devices.review_owner_access": { input: Record<string, never>; output: OwnerAccessReview };
  "devices.end_owner_access": { input: { revision: string; device_ids: string[] }; output: Done };
};

// Use the normal engine call while the generated contracts catch up.
const useOwnerAccessCall = useCall as unknown as () => <N extends keyof OwnerAccessOperations>(
  op: N,
  input: OwnerAccessOperations[N]["input"],
  signal?: AbortSignal,
) => Promise<OwnerAccessOperations[N]["output"]>;

/** Only the host computer can review this. A paired owner device is one of those under review. */
export function TeamOwnerAccess() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const [open, setOpen] = useState(false);
  if (me.data?.host_owner !== true) return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Review owner access")}
      </Button>
      {open && <OwnerAccess close={() => setOpen(false)} />}
    </>
  );
}

function OwnerAccess({ close }: { close: () => void }) {
  const call = useOwnerAccessCall();
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<OwnerAccessReview>();
  const [chosen, setChosen] = useState<string[]>([]);
  const [error, setError] = useState<EngineError["code"]>();
  const [saving, setSaving] = useState(false);
  const [done, setDone] = useState(false);
  const start = useRef<HTMLParagraphElement>(null);

  useEffect(() => {
    const request = new AbortController();
    void call("devices.review_owner_access", {}, request.signal)
      .then((next) => {
        if (!request.signal.aborted) setReview(next);
      })
      .catch((cause: unknown) => {
        if (!request.signal.aborted) setError(asError(cause).code);
      });
    return () => request.abort();
  }, [attempt, call]);

  useEffect(() => {
    if (review) start.current?.focus();
  }, [review]);

  const refresh = () => {
    setReview(undefined);
    setChosen([]);
    setError(undefined);
    setAttempt((count) => count + 1);
  };
  const end = async () => {
    if (!review || saving) return;
    setSaving(true);
    setError(undefined);
    try {
      await call("devices.end_owner_access", { revision: review.revision, device_ids: chosen });
      setDone(true);
    } catch (cause) {
      setError(asError(cause).code);
    } finally {
      setSaving(false);
    }
  };
  // After a lost reply only the exact same request is safe to repeat, so the choice is fixed.
  const retry = review && error === "uncertain";
  return (
    <Dialog
      open
      title={t("Who has owner access")}
      onOpenChange={(open) => !open && !saving && close()}
      actions={
        <>
          <Button disabled={saving} onClick={close}>
            {done ? t("Done") : t("Cancel")}
          </Button>
          {!done && error && !retry && <Button onClick={refresh}>{t("Review again")}</Button>}
          {!done && review && (!error || retry) && (chosen.length > 0 || review.invites.length > 0) && (
            <Button kind="danger" busy={saving} onClick={() => void end()}>
              {retry ? t("Try the same change again") : t("End owner access")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        {done ? (
          <p role="status">{t("Owner access was ended.")}</p>
        ) : (
          <>
            {error && (
              <p role="alert" className="text-fail">
                {ownerAccessProblem(error)}
              </p>
            )}
            <p tabIndex={-1} ref={start}>
              {t(
                "Ownership of this team cannot move to a teammate yet. Owner access covers every workspace, saved sign-in and AI account on this server, not just this team.",
              )}
            </p>
            <p>{t("This computer always keeps owner access. You can end it on other devices.")}</p>
            {review ? (
              <OwnerAccessChoice
                review={review}
                chosen={chosen}
                onChange={setChosen}
                disabled={saving || error !== undefined}
              />
            ) : (
              !error && <p role="status">{t("Checking owner access…")}</p>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

export function ownerAccessProblem(code: EngineError["code"]) {
  if (code === "conflict") return t("Owner access changed. Review the current devices and codes.");
  if (code === "uncertain") return t("Chausar did not receive a reply. You can try this same change again.");
  return t("Could not check owner access. Review again to continue.");
}

export function OwnerAccessChoice({
  review,
  chosen,
  onChange,
  disabled,
}: {
  review: OwnerAccessReview;
  chosen: string[];
  onChange: (ids: string[]) => void;
  disabled?: boolean;
}) {
  return (
    <>
      {review.devices.length ? (
        <>
          <h3 className="font-semibold">{t("Devices with owner access")}</h3>
          <p className="text-fg2">
            {t("Choose the devices to sign out. They can only come back with a new code.")}
          </p>
          <ul aria-label={t("Devices with owner access")} className="space-y-2">
            {review.devices.map((device) => (
              <li key={device.id}>
                <Checkbox
                  label={device.name}
                  checked={chosen.includes(device.id)}
                  disabled={disabled}
                  onChange={(on) =>
                    onChange(on ? [...chosen, device.id] : chosen.filter((id) => id !== device.id))
                  }
                />
                <p className="pl-6 text-sm text-fg2">
                  {device.platform && <>{device.platform} · </>}
                  <Time at={device.last_seen_at ?? device.created_at} />
                </p>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <p>{t("No other device has owner access.")}</p>
      )}
      {review.invites.length > 0 && (
        <>
          <h3 className="font-semibold">{t("Unused owner codes to cancel")}</h3>
          <ul aria-label={t("Unused owner codes to cancel")} className="list-inside list-disc">
            {review.invites.map((invite) => (
              <li key={invite.id}>
                {invite.name ?? t("Unnamed code")} · {t("Expires")} <Time at={invite.expires_at} />
              </li>
            ))}
          </ul>
        </>
      )}
      <p className="text-sm text-fg2">
        {t("Codes for members and viewers stay active. Check them under Unused codes.")}
      </p>
    </>
  );
}
