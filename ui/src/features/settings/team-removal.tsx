import { useEffect, useRef, useState } from "react";
import type { Done, Role } from "@/contracts";
import { asError, type EngineError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Time } from "@/kit";

export type TeamRemovalTarget = { workspace_id: string; personal_id: string; name: string };

export type TeamRemovalReview = {
  revision: string;
  workspace_id: string;
  workspace_name: string;
  personal_id: string;
  member_name: string;
  devices: { id: string; name: string; role: Role; platform: string | null; created_at: number }[];
  invites: { id: string; name: string | null; expires_at: number }[];
};

type TeamRemovalOperations = {
  "devices.preview_remove_team_member": { input: { personal_id: string }; output: TeamRemovalReview };
  "devices.remove_team_member": { input: { personal_id: string; revision: string }; output: Done };
};

// Use the normal engine call while the generated contracts catch up.
const useTeamRemovalCall = useCall as unknown as () => <N extends keyof TeamRemovalOperations>(
  op: N,
  input: TeamRemovalOperations[N]["input"],
  signal?: AbortSignal,
) => Promise<TeamRemovalOperations[N]["output"]>;

export function TeamRemoval({ target, close }: { target: TeamRemovalTarget; close: () => void }) {
  const call = useTeamRemovalCall();
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<TeamRemovalReview>();
  const [error, setError] = useState<EngineError["code"]>();
  const [saving, setSaving] = useState(false);
  const [done, setDone] = useState(false);
  const reviewStart = useRef<HTMLParagraphElement>(null);
  const { workspace_id: workspace, personal_id: personal } = target;

  useEffect(() => {
    const request = new AbortController();
    void call("devices.preview_remove_team_member", { personal_id: personal }, request.signal)
      .then((next) => {
        if (request.signal.aborted) return;
        if (next.workspace_id === workspace && next.personal_id === personal) setReview(next);
        else setError("conflict");
      })
      .catch((cause: unknown) => {
        if (!request.signal.aborted) setError(asError(cause).code);
      });
    return () => request.abort();
  }, [attempt, call, personal, workspace]);

  useEffect(() => {
    if (review) reviewStart.current?.focus();
  }, [review]);

  const refresh = () => {
    setReview(undefined);
    setError(undefined);
    setAttempt((count) => count + 1);
  };
  const remove = async () => {
    if (!review || saving) return;
    setSaving(true);
    setError(undefined);
    try {
      await call("devices.remove_team_member", {
        personal_id: review.personal_id,
        revision: review.revision,
      });
      setDone(true);
    } catch (cause) {
      setError(asError(cause).code);
    } finally {
      setSaving(false);
    }
  };
  const retry = review && error === "uncertain";
  return (
    <Dialog
      open
      title={t("Remove {name} from this workspace?", { name: review?.member_name ?? target.name })}
      onOpenChange={(open) => !open && !saving && close()}
      actions={
        <>
          <Button disabled={saving} onClick={close}>
            {done ? t("Done") : t("Cancel")}
          </Button>
          {!done && error && !retry && <Button onClick={refresh}>{t("Review again")}</Button>}
          {!done && review && (!error || retry) && (
            <Button kind="danger" busy={saving} onClick={() => void remove()}>
              {retry ? t("Retry reviewed removal") : t("Remove teammate from workspace")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        {done && review ? (
          <p role="status">
            {t("{name} was removed from {workspace}.", {
              name: review.member_name,
              workspace: review.workspace_name,
            })}
          </p>
        ) : (
          <>
            {error && (
              <p role="alert" className="text-fail">
                {removalProblem(error)}
              </p>
            )}
            {review ? (
              <>
                <p tabIndex={-1} ref={reviewStart} className="font-semibold">
                  {review.workspace_name}
                </p>
                <TeamRemovalImpact review={review} />
              </>
            ) : (
              !error && <p role="status">{t("Checking team access…")}</p>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

export function removalProblem(code: EngineError["code"]) {
  if (code === "conflict") return t("Team access changed. Review the current devices and invitations.");
  if (code === "uncertain")
    return t("Chausar did not receive a reply. You can retry this same reviewed removal.");
  return t("Could not check the team removal. Review again to continue.");
}

export function TeamRemovalImpact({ review }: { review: TeamRemovalReview }) {
  return (
    <>
      {review.devices.length ? (
        <>
          <p>
            {t(
              "All listed devices will lose access to this workspace. Their open connections will close, and they can reconnect to their other workspaces.",
            )}
          </p>
          <h3 className="font-semibold">{t("Confirmed devices losing access")}</h3>
          <ul aria-label={t("Confirmed devices losing access")} className="list-inside list-disc">
            {review.devices.map((device) => (
              <li key={device.id}>
                {device.name} · {device.role === "member" ? t("Member") : t("Viewer")}
                {device.platform && <> · {device.platform}</>} · <Time at={device.created_at} />
              </li>
            ))}
          </ul>
        </>
      ) : (
        <p>{t("This teammate has no confirmed devices with access to this workspace.")}</p>
      )}
      <h3 className="font-semibold">{t("Unused invitations to cancel")}</h3>
      {review.invites.length ? (
        <ul aria-label={t("Unused invitations to cancel")} className="list-inside list-disc">
          {review.invites.map((invite) => (
            <li key={invite.id}>
              {invite.name ?? t("Unnamed invitation")} · {t("Expires")} <Time at={invite.expires_at} />
            </li>
          ))}
        </ul>
      ) : (
        <p>{t("No unused invitations for this teammate in this workspace.")}</p>
      )}
    </>
  );
}
