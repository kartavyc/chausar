import type { Provider } from "@/engine";
import { locale, t } from "@/i18n";

/** Optional on older engines and absent for anyone who cannot manage accounts. */
type Saved = Provider & {
  continuity?: {
    revision: string;
    in_use: boolean;
    waiting: boolean;
    backup: boolean;
    expires_soon: boolean;
    expires_at?: number | null;
  } | null;
};

export const continuity = (p: Saved) => (p.connected ? p.continuity : undefined);
export const reviewedConnection = (p: Provider) => {
  const review = continuity(p);
  return review ? { reviewed_connection: review.revision } : {};
};

export function deadline(p: Provider) {
  const saved = continuity(p);
  const at = saved?.expires_soon && saved.expires_at;
  if (!at || !Number.isSafeInteger(at) || at <= Date.now() || at > 8.64e15) return;
  const when = new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    hour: "numeric",
    minute: "2-digit",
    timeZoneName: "short",
  }).format(at);
  return t(
    "Sign in again by {when} to keep chats and scheduled work running. Check the account before continuing.",
    { when },
  );
}

export function impact(p: Provider, action: "stop" | "login" | "copy") {
  const saved = continuity(p);
  if (!saved) return "";
  return [
    action !== "copy" &&
      saved.in_use &&
      t("A chat or other work is using this AI. Let it finish before making a change."),
    saved.waiting && t("Work is waiting for this connection. It may resume as soon as the AI is ready."),
    action !== "copy" &&
      p.default &&
      t("This is the usual AI. You can choose another ready account in AI settings."),
    action !== "copy" &&
      saved.backup &&
      t("This is a backup. If you replace or remove it, review your backup list."),
    action === "login" &&
      (p.codex_account && !p.account && !p.answered_at && !p.works_here
        ? t(
            "Your label is saved. Sign in with the ChatGPT account you want to use. Workspace access stays off until you allow it.",
          )
        : t(
            "Use the same account to continue existing work. For a different account, check workspace access before resuming.",
          )),
  ]
    .filter(Boolean)
    .join(" ");
}

export function savedAccount(p: Provider) {
  return p.account && p.state !== "needs_sign_in" ? t("Account · {account}", { account: p.account }) : "";
}
