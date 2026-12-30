import type { Output } from "@/engine";
import { t, tn } from "@/i18n";
import { Facts, cx } from "@/kit";

export type ClientKeySettingsOutput = Output<"devices.client_key_settings"> & {
  scripts_off?: string[];
  requests_per_minute?: number | null;
  key_limit?: number | null;
  keys_in_use?: number | null;
};

export type ClientKeyCapacity = {
  inUse: number;
  limit: number;
  atLimit: boolean;
};

export type ClientKeyLimits = {
  requestsPerMinute?: number;
  capacity?: ClientKeyCapacity;
};

function wholeNumber(value: unknown, min: number): number | undefined {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= min ? value : undefined;
}

/** Read optional server-reported limits without inventing values for older engines. */
export function clientKeyLimits(data: ClientKeySettingsOutput): ClientKeyLimits {
  const requestsPerMinute = wholeNumber(data.requests_per_minute, 1);
  const limit = wholeNumber(data.key_limit, 1);
  const inUse = wholeNumber(data.keys_in_use, 0);
  return {
    requestsPerMinute,
    capacity:
      limit !== undefined && inUse !== undefined ? { inUse, limit, atLimit: inUse >= limit } : undefined,
  };
}

export function clientKeyLimitReached(capacity: ClientKeyCapacity): string {
  return t(
    "Client key limit reached ({used} of {limit}). Revoke an unrevoked MCP or model API key in any workspace to create another.",
    { used: capacity.inUse, limit: capacity.limit },
  );
}

export function ClientKeyLimitsSummary({
  limits,
  className,
}: {
  limits: ClientKeyLimits;
  className?: string;
}) {
  if (!limits.capacity && limits.requestsPerMinute === undefined) return null;
  return (
    <div className={cx("space-y-2 rounded-md border border-line px-3 py-2.5 text-sm", className)}>
      <Facts
        rows={[
          [
            t("Client keys in use"),
            limits.capacity
              ? t("{used} of {limit} across all workspaces", {
                  used: limits.capacity.inUse,
                  limit: limits.capacity.limit,
                })
              : null,
          ],
          [
            t("Requests a minute per key"),
            limits.requestsPerMinute !== undefined
              ? tn(limits.requestsPerMinute, "1 request a minute", "{n} requests a minute")
              : null,
          ],
        ]}
      />
      {limits.capacity && (
        <p className="text-fg2">
          {t(
            "Counts unrevoked MCP and model API keys across all workspaces on this computer, including keys whose member access ended until revoked.",
          )}
        </p>
      )}
      {limits.requestsPerMinute !== undefined && (
        <p className="text-fg2">
          {t("Each key has its own per-minute limit across all requests, including reads.")}
        </p>
      )}
    </div>
  );
}
