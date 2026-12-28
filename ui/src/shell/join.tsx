import { type RefObject, useState } from "react";
import { Laptop, Link2, Server } from "lucide-react";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { PrivateNetwork } from "./private-network";
import { addServer, isOwnComputer, openServer, servers } from "@/engine/servers";
import { inspectInvitation, invitation, joinInvitation, type Review } from "@/engine/invitation";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, useNow, useStore } from "@/kit";
import { go } from "./router";

export function WelcomeInvites({ current, onContinue }: { current: string; onContinue: () => void }) {
  const [open, set] = useState(false);
  const saved = useStore(servers);
  usePrivateOnly();
  const others = window.__CHAUSAR__
    ? saved.servers.filter((s) => s.url !== current && canConnect(s.url))
    : [];
  return (
    <>
      <Button kind="primary" icon={isOwnComputer(current) ? Laptop : Server} onClick={onContinue}>
        {isOwnComputer(current)
          ? t("This computer")
          : t("Continue on {host}", { host: new URL(current).host })}
      </Button>
      <Button icon={Link2} onClick={() => set(true)}>
        {t("Join by invitation")}
      </Button>
      {others.map((s) => (
        <Button
          key={s.id}
          onClick={() => {
            go("/", { replace: true });
            openServer(s.id);
          }}
        >
          {isOwnComputer(s.url) ? t("This computer") : t("Open {name}", { name: new URL(s.url).host })}
        </Button>
      ))}
      {open && <Join onClose={() => set(false)} />}
    </>
  );
}

export function Join({
  onClose,
  initial = "",
  returnTo,
}: {
  onClose: () => void;
  initial?: string;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  usePrivateOnly();
  const saved = useStore(servers);
  const [text, setText] = useState(initial);
  const [review, show] = useState<Review>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState<string>();
  const now = useNow(true);
  const ticket = invitation(text);
  const desktop = !!window.__CHAUSAR__;
  const blocked = !!ticket && !canConnect(ticket.origin);
  const has = () => ticket && servers.get().servers.some((s) => s.id === new URL(ticket.origin).host);
  const existing = ticket ? saved.servers.find((s) => s.id === new URL(ticket.origin).host) : undefined;
  const expired = review && now >= review.expires_at;
  const submit = async () => {
    if (!ticket || has() || busy || expired || !canConnect(ticket.origin)) return;
    if (!desktop) {
      // Browsers keep each credential on its own origin.
      window.location.assign(ticket.origin + "/pair#code=" + ticket.code);
      return;
    }
    wait(true);
    fail(undefined);
    try {
      if (!review) {
        show(await inspectInvitation(ticket));
        return;
      }
      const redeem = async () => {
        if (has()) return;
        const token = await joinInvitation(ticket, review);
        if (has() || !canConnect(ticket.origin)) return;
        // Never open an old workspace's specific document or chat on another server.
        go("/chat", { replace: true });
        addServer({ url: ticket.origin, token });
        onClose();
      };
      if (navigator.locks) await navigator.locks.request("chausar.join", redeem);
      else await redeem();
    } catch (e) {
      show(undefined);
      const reason = e instanceof Error ? e.message : "";
      fail(
        reason === "rate"
          ? t("Too many attempts. Wait a minute and try again.")
          : reason === "invalid"
            ? t("This invitation has changed, expired or already been used. Ask for a new one.")
            : t(
                "Could not confirm the connection. Check the address and ask the owner to check this device before retrying.",
              ),
      );
    } finally {
      wait(false);
    }
  };
  const problem = blocked
    ? t("This address is blocked. Ask for an invitation with a private IP address.")
    : existing
      ? t("You already have a login here. Use another browser profile for a different person.")
      : expired
        ? t("This invitation has expired. Ask for a new one.")
        : error;
  return (
    <Dialog
      open
      returnTo={returnTo}
      title={t("Join by invitation")}
      width="md"
      onOpenChange={(v) => {
        if (!v && !busy) onClose();
      }}
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          {existing ? (
            <Button
              kind="primary"
              disabled={blocked || !canConnect(existing.url)}
              onClick={() => {
                onClose();
                go("/", { replace: true });
                openServer(existing.id);
              }}
            >
              {t("Open existing login")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              disabled={!ticket || expired || blocked}
              onClick={() => void submit()}
            >
              {review ? t("Join server") : t("Review invitation")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {desktop && !review && !busy && <PrivateNetwork />}
        {!review && (
          <Field
            label={t("One-time invitation link")}
            error={
              text.trim() && !ticket
                ? t("Paste the full secure link from Phones and computers, including the code.")
                : undefined
            }
          >
            <Input
              autoFocus
              autoComplete="off"
              spellCheck={false}
              disabled={busy}
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                fail(undefined);
              }}
            />
          </Field>
        )}
        {ticket ? (
          <>
            <p className="rounded-lg bg-inner p-3 font-medium break-all">{ticket.origin}</p>
            <p className="text-sm text-fg2">
              {ticket.local
                ? t("This address only works on this computer.")
                : t("Continue only if you know who runs this server.")}
            </p>
          </>
        ) : (
          <p className="text-sm text-fg2">
            {t("Ask the owner to copy your link from Phones and computers. No local work will be moved.")}
          </p>
        )}
        {review && !problem && (
          <>
            {review.name && (
              <h3 className="font-semibold break-all">
                <bdi>{review.name}</bdi>
              </h3>
            )}
            <p>
              {review.role === "owner"
                ? t("Owner · You will have full administrative access.")
                : review.role === "member"
                  ? t("Member · You can chat and work with others.")
                  : t("Viewer · You can read work.")}
            </p>
            {review.every ? (
              <p className="font-semibold">{t("All current and future workspaces")}</p>
            ) : (
              <ul className="divide-y divide-line rounded-lg border border-line">
                {review.rooms.map((room, i) => (
                  <li key={i} className="p-3 break-words">
                    <bdi>{room.name}</bdi>
                  </li>
                ))}
              </ul>
            )}
            <p>{t("The server owner can see work in all these spaces, including personal chats.")}</p>
            <p role="status" className="text-sm text-fg2">
              {t("Expires in {n}s", { n: Math.ceil((review.expires_at - now) / 1000) })}
            </p>
          </>
        )}
        {problem && (
          <p role="alert" className="text-fail">
            {problem}
          </p>
        )}
      </div>
    </Dialog>
  );
}
