import type { ReactNode } from "react";
import type { McpServer } from "@/contracts";
import { useHasAll, useOp } from "@/engine";
import { packageRef } from "@/features/market";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";

// A package owns its main server, including the account family. Route removal
// through its dependency checks. Never trust the origin string on its own.
export function ServerPackage({
  s,
  disabled,
  children,
}: {
  s: McpServer;
  disabled: boolean;
  children: ReactNode;
}) {
  const supported = useHasAll(["market.installed", "market.installation", "market.get"]);
  const candidate = supported && !s.account_of && s.origin.startsWith("market:mcp/");
  const packages = useOp("market.installed", { kind: "mcp" }, { enabled: candidate, topics: ["market"] });
  const listing =
    candidate &&
    packages.data?.items.find(
      (item) =>
        item.kind === "mcp" && "market:mcp/" + item.id === s.origin.split(":mkp_")[0] && item.installed,
    );
  const installation = listing && listing.installed?.installation;
  const saved = useOp(
    "market.installation",
    { installation: installation || "" },
    { enabled: !!installation, topics: ["market"] },
  );
  if (!candidate) return children;
  if (packages.error) return <ErrorNote error={packages.error} onRetry={() => void packages.refetch()} />;
  if (packages.isPending) return <Waiting />;
  if (!listing || !installation) return children;
  if (saved.error) return <ErrorNote error={saved.error} onRetry={() => void saved.refetch()} />;
  if (saved.isPending) return <Waiting />;
  if (
    saved.data?.installation !== installation ||
    !saved.data.items.some((i) => i.kind === "mcp" && i.id === s.id)
  )
    return children;
  return (
    <Button size="sm" disabled={disabled} onClick={() => openPanel("package", packageRef(listing))}>
      {t("Manage or remove package")}
    </Button>
  );
}
