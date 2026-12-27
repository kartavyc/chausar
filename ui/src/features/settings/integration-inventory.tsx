import { useOp } from "@/engine";
import { locale, t } from "@/i18n";
import { ErrorNote, Section, Waiting } from "@/kit";

type InventoryRow = {
  kind: "app" | "tool_server";
  provider?: string | null;
  connected_members: number;
  shared: number;
};
type Inventory = {
  workspaces: number;
  connected_members: number;
  shared: number;
  rows: InventoryRow[];
};

// Keep the operation typed until the contracts are regenerated with the engine.
declare module "@/contracts" {
  interface Ops {
    "connections.inventory": { input: import("@/contracts").Empty; output: Inventory | null };
  }
}

export function IntegrationInventory() {
  const query = useOp(
    "connections.inventory",
    {},
    { topics: ["mcp", "mcp_offers", "workspaces", "holds", "devices"] },
  );
  const data = query.data;
  const number = new Intl.NumberFormat(locale());

  return (
    <Section title={t("Integration inventory")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : data === undefined ? (
        <Waiting />
      ) : data === null ? (
        <p className="text-sm text-fg2">
          {t("Open a workspace in a saved team to see its integration counts.")}
        </p>
      ) : (
        <div className="space-y-4">
          <p className="text-sm text-fg2">
            {t(
              "Counts use saved app connections and enabled tool servers in this team’s workspaces. Each member counts once per row.",
            )}
          </p>
          <dl className="flex flex-wrap gap-x-8 gap-y-3">
            {(
              [
                [t("Workspaces counted"), data.workspaces],
                [t("Members with personal integrations"), data.connected_members],
                [t("Shared integrations"), data.shared],
              ] as const
            ).map(([label, count]) => (
              <div key={label}>
                <dt className="text-sm text-fg2">{label}</dt>
                <dd className="text-lg font-semibold tabular-nums">{number.format(count)}</dd>
              </div>
            ))}
          </dl>
          {data.rows.length === 0 ? (
            <p className="text-sm text-fg2">{t("This team has no integrations to count.")}</p>
          ) : (
            <table className="w-full table-fixed text-sm" aria-label={t("Integrations by provider")}>
              <thead className="text-fg2">
                <tr className="border-b border-line">
                  <th scope="col" className="w-2/5 py-2 pr-2 text-left font-medium">
                    {t("Integration")}
                  </th>
                  <th scope="col" className="px-2 py-2 text-right font-medium">
                    {t("Connected members")}
                  </th>
                  <th scope="col" className="py-2 pl-2 text-right font-medium">
                    {t("Shared integrations")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {data.rows.map((row) => (
                  <tr key={row.kind + "/" + (row.provider ?? "")} className="border-b border-line">
                    <th scope="row" className="break-words py-2 pr-2 text-left font-medium">
                      {row.kind === "tool_server"
                        ? t("Tool servers (MCP)")
                        : (row.provider ?? t("Other apps"))}
                    </th>
                    <td className="px-2 py-2 text-right tabular-nums">
                      {number.format(row.connected_members)}
                    </td>
                    <td className="py-2 pl-2 text-right tabular-nums">{number.format(row.shared)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      )}
    </Section>
  );
}
