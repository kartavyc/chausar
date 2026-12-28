import { useState } from "react";
import type { EmailSession } from "@/contracts";
import { type Input, type Output, useCall, useHasAll } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, confirm, toast, useNow } from "@/kit";
import { CodeField, PersonCheck } from "./code-fields";

type Props = {
  session: EmailSession;
  page?: URL;
  busy: boolean;
  run: (action: () => Promise<void>) => Promise<void>;
};

function savedSigninsLoss() {
  return t(
    "If you delete this account as the owner on the computer running Chausar, or delete the email account signed in there from a paired device, you permanently delete saved browser sign-ins in every workspace on that computer. You will need to enter the usernames and passwords again. Deleting a different email account from a paired device leaves those sign-ins in place.",
  );
}

export function Consequences({ email, count }: { email: string; count: number }) {
  return (
    <div className="space-y-2 break-words">
      <p className="font-medium">{t("Delete the email account for {email} on this server?", { email })}</p>
      <p>
        {t(
          "This permanently removes the account, its codes and its passkeys. It signs this account out on every device.",
        )}{" "}
        {tn(count, "You have 1 active session.", "You have {n} active sessions.")}
      </p>
      <p>{savedSigninsLoss()}</p>
      <p>
        {t("Workspaces, files, device access, other accounts, subscriptions and credits stay as they are.")}
      </p>
      <p>
        {t(
          "This does not erase backups or records held by email and verification providers. The server keeps delivery receipts and short-term limits on code requests.",
        )}
      </p>
    </div>
  );
}

export async function confirmDeletion(
  call: ReturnType<typeof useCall>,
  email: string,
  proof: Omit<Input<"account.delete">, "confirm">,
) {
  const confirmed = await confirm({
    title: t("Permanently delete this account?"),
    about: [
      t("This deletes {email} on this server and ends all its sessions. You cannot undo this.", {
        email,
      }),
      savedSigninsLoss(),
    ].join(" "),
    action: t("Delete email account permanently"),
    danger: true,
  });
  if (!confirmed) return;
  await call("account.delete", { ...proof, confirm: true });
  toast(t("Email account deleted from this server"));
}

export function DeleteAccount({ session, page, busy, run }: Props) {
  const available = useHasAll(["account.review_deletion", "account.request_deletion_code", "account.delete"]);
  const call = useCall();
  const now = useNow();
  const [review, setReview] = useState<Output<"account.review_deletion">>();
  const [challenge, setChallenge] = useState<Output<"account.request_deletion_code">>();
  if (!available) return null;
  if (!review || review.account_id !== session.account_id || review.email !== session.email)
    return (
      <div>
        <Button
          disabled={busy}
          kind="danger"
          onClick={() =>
            void run(async () => {
              setReview(await call("account.review_deletion", {}));
            })
          }
        >
          {t("Review account deletion")}
        </Button>
      </div>
    );

  const details = <Consequences email={review.email} count={review.active_sessions} />;
  return (
    <div className="space-y-3 border-t border-line pt-4">
      {details}
      {!page ? (
        <p>{t("Open Chausar separately from the person check page to request a deletion code.")}</p>
      ) : challenge ? (
        now >= challenge.expires_at ? (
          <p role="status">{t("The code has expired. Start again for a new one.")}</p>
        ) : (
          <form
            className="space-y-3"
            key="delete"
            onSubmit={(event) => {
              event.preventDefault();
              const code = String(new FormData(event.currentTarget).get("code")).trim();
              event.currentTarget.reset();
              void run(() =>
                confirmDeletion(call, review.email, {
                  review: review.review,
                  request_id: challenge.request_id,
                  code,
                }),
              );
            }}
          >
            <CodeField email={review.email} />
            <Button type="submit" kind="danger" busy={busy}>
              {t("Continue to confirmation")}
            </Button>
          </form>
        )
      ) : (
        <form
          className="space-y-3"
          key="deletion-proof"
          onSubmit={(event) => {
            event.preventDefault();
            const proof = String(new FormData(event.currentTarget).get("proof")).trim();
            event.currentTarget.reset();
            void run(async () => {
              setChallenge(await call("account.request_deletion_code", { review: review.review, proof }));
            });
          }}
        >
          <p>
            {t(
              "Wait at least a minute after your last code. Complete a new person check, then request a separate deletion code.",
            )}
          </p>
          <PersonCheck page={page} />
          <Button type="submit" busy={busy}>
            {t("Email me a deletion code")}
          </Button>
        </form>
      )}
      <div className="flex flex-wrap gap-2">
        {challenge && (
          <Button disabled={busy} onClick={() => setChallenge(undefined)}>
            {t("Start again")}
          </Button>
        )}
        <Button
          kind="ghost"
          disabled={busy}
          onClick={() => {
            setChallenge(undefined);
            setReview(undefined);
          }}
        >
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}
