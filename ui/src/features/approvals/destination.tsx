/** Where it goes and where it leaves from: the address, the service, the sending account. */
import type { Approval } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { StateIcon, nice } from "@/kit";
import { everyone, pageOf } from "./who";

/** The service this would go through, when it needs an account and none is connected yet: then a yes
 * could only fail, so the card offers to connect it instead. */
export function useNotConnected(a: Approval): { id: string; name: string } | null {
  const connector = a.facts.connector;
  const listed = useOp("connectors.list", {}, { enabled: Boolean(connector) });
  const card = listed.data?.connectors.find((c) => c.id === connector);
  return connector && card?.needs_account && !card.connections.length
    ? { id: connector, name: card.name }
    : null;
}

export function Destination({
  approval: a,
  changed,
  fresh,
}: {
  approval: Approval;
  /** The address the owner typed instead. */
  changed?: string;
  /** The facts are already about the typed address, so its name and note may be shown. */
  fresh?: boolean;
}) {
  const { connector, account, recipient_name: name, recipient_note: note } = a.facts;
  const listed = useOp("connectors.list", {}, { enabled: Boolean(connector) });
  const card = listed.data?.connectors.find((c) => c.id === connector);
  const all = everyone(a.facts);
  // A substring of the headline can be a different address. Show the full, isolated destinations.
  const said = all.length === 1 && a.summary === all[0];
  const page = pageOf(a);
  const parts = [
    !page && connector && (card?.name ?? nice(connector)),
    account && t("from {account}", { account }),
    card?.needs_account && !card.connections.length && t("not connected yet"),
  ].filter(Boolean);
  return (
    <>
      {page && (
        <p dir="ltr" className="text-sm text-fg2 wrap-anywhere">
          {page}
        </p>
      )}
      {all.length > 0 && !said && (
        <p className="text-sm text-fg2 wrap-anywhere">
          {t("Goes to")}{" "}
          {all.map((address, index) => (
            <span key={index}>
              {index > 0 && ", "}
              <bdi>{address}</bdi>
            </span>
          ))}
        </p>
      )}
      {parts.length > 0 && (
        <p className="text-sm text-fg2 wrap-anywhere">
          <bdi>{parts.join(" · ")}</bdi>
        </p>
      )}
      {changed && (
        <p className="mt-1 flex items-center gap-1.5 font-medium wrap-anywhere">
          <StateIcon tone="needs" />{" "}
          {t("You changed it to {address}", {
            address: fresh && name && name !== changed ? `${name}, ${changed}` : changed,
          })}
        </p>
      )}
      {/* The moment to look twice, so it is not one more grey fact in the line. */}
      {note && (fresh || !changed) && (
        <p className="mt-1 flex items-center gap-1.5 font-medium">
          <StateIcon tone="needs" /> {note}
        </p>
      )}
    </>
  );
}
