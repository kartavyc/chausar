import type { Transport } from "@/contracts";

export function usesLegacySse(transport: Transport) {
  return transport.kind === "http" && "legacy_sse" in transport && transport.legacy_sse === true;
}
