/** Where it goes and where it leaves from: the address, the service, the sending account. */
import type { Approval } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { StateIcon, nice } from "@/kit";
import { recipientNote } from "./review-words";
import { everyone, pageOf } from "./who";

/** A yes without a connected account could only fail. Connecting comes first. */
export function useNotConnected(a: Approval): { id: string; name: string } | null {
  const connector = a.facts.connector;
  const listed = useOp("connectors.list", {}, { enabled: Boolean(connector) });
  const card = listed.data?.connectors.find((c) => c.id === connector);
  return connector && card?.needs_account && !card.connections.length
    ? { id: connector, name: card.name }
    : null;
}

export function Destination({ approval: a, changed }: { approval: Approval; changed?: string }) {
  const { connector, account, recipient_name: name, recipient_note: note } = a.facts;
  const listed = useOp("connectors.list", {}, { enabled: Boolean(connector) });
  const card = listed.data?.connectors.find((c) => c.id === connector);
  const page = pageOf(a);
  const all = everyone(a.facts);
  // Only an exact, checked row in an open review can stand in for an address.
  // A substring in a summary or the caller's own "To" is never enough.
  const lines = a.state === "pending" ? a.facts.shown?.filter((s) => !s.written) : undefined;
  const recipients = all.filter(
    (address) => !lines?.some((s) => ["To", "Cc", "Bcc"].includes(s.label) && s.text === address),
  );
  const from = !!account && !lines?.some((s) => s.label === "From" && s.text === account);
  const service =
    !page &&
    connector &&
    !lines?.some((s) => s.label === "Made by") &&
    (card?.name ?? (connector === "mcp" ? "MCP" : nice(connector)));
  return (
    <div className="mt-2 min-w-0 space-y-1 text-sm wrap-anywhere empty:hidden">
      {page && <p dir="ltr">{page}</p>}
      {(recipients.length > 0 || name) && (
        <p>
          <span className="text-fg2">{t("Goes to")}</span> {name && <bdi className="font-medium">{name}</bdi>}
          {name && recipients.length > 0 && " · "}
          {recipients.map((address, index) => (
            <span key={index}>
              {index > 0 && ", "}
              <bdi>{address}</bdi>
            </span>
          ))}
        </p>
      )}
      {(service || from) && (
        <p className="text-fg2">
          {service && <bdi>{service}</bdi>}
          {service && from && " · "}
          {from && account && <bdi className="text-fg">{t("from {account}", { account })}</bdi>}
        </p>
      )}
      {changed && (
        <p className="flex items-start gap-1.5 font-medium">
          <StateIcon tone="needs" />
          {t("You changed it to {address}", { address: changed })}
        </p>
      )}
      {note && (
        <p className="flex items-start gap-1.5 font-medium">
          <StateIcon tone="needs" /> {recipientNote(note)}
        </p>
      )}
    </div>
  );
}
