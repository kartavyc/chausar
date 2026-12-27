import type { DirectPeer } from "@/contracts";
import { cleanName, passesFor, skeleton } from "@/features/agents/names";
import { t } from "@/i18n";

const name = (p: DirectPeer) => (p.owner ? t("Server owner") : cleanName(p.name) || t("Member"));
export function display(p: DirectPeer, all: DirectPeer[]) {
  const title = name(p);
  const same =
    passesFor(title) ||
    skeleton(title) === skeleton(t("Server owner")) ||
    all.some((other) => other.key !== p.key && skeleton(name(other)) === skeleton(title));
  return same && !p.owner ? title + " · " + p.key.slice(-6) : title;
}
