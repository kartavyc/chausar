import type { Pairing } from "@/contracts";
import { useCurrentServer } from "@/engine";
import { invitation } from "@/engine/invitation";
import { t } from "@/i18n";
import { CopyButton } from "@/kit";

/** Old servers may put the bind address in a ticket. Never encourage
 * opening such a link on a different machine or showing its QR code. */
export function useTicket(code?: Pairing) {
  const server = useCurrentServer();
  const link = code?.url && invitation(code.url);
  if (!link || link.origin !== new URL(server.url).origin || link.code !== code.code) return null;
  return { ...link, url: code.url! };
}

export function MemberPhoneLink({ code }: { code: Pairing }) {
  const ticket = useTicket(code);
  if (!ticket || ticket.local || code.role !== "member") return null;
  return (
    <div className="flex items-center gap-2 text-sm">
      <CopyButton text={ticket.origin + "/phone/#code=" + ticket.code} label={t("Copy phone chat link")} />
      {t("Member chat on a phone")}
    </div>
  );
}

export function TicketLink({ code, name }: { code: Pairing; name: string }) {
  const ticket = useTicket(code);
  if (!ticket) return null;
  return (
    <>
      <div className="flex items-center gap-2 text-sm">
        <CopyButton text={ticket.url} label={t("Copy invitation for {name}", { name })} />
        {ticket.local ? t("Link for this computer") : t("Invitation link")}
      </div>
      <div className="flex items-center gap-2 text-sm">
        <CopyButton
          text={"chausar://join/#" + ticket.url}
          label={t("Copy desktop invitation for {name}", { name })}
        />
        {t("Open in the desktop app")}
      </div>
      <MemberPhoneLink code={code} />
      {code.qr_svg && !ticket.local && (
        <details className="mt-2 text-sm">
          <summary className="cursor-pointer">{t("Show QR code")}</summary>
          <img
            className="mx-auto size-48 max-w-full rounded-md bg-[#fff] p-2"
            alt={t("Code to scan with the camera")}
            src={"data:image/svg+xml;utf8," + encodeURIComponent(code.qr_svg)}
          />
        </details>
      )}
    </>
  );
}
