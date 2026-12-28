/** An edited request is another request: what it costs and who it reaches is worked out again. */
import { useEffect, useState } from "react";
import type { Approval, Facts } from "@/contracts";
import { type EngineError, useHas, useOp } from "@/engine";

export type Looked = {
  /** About the call as it is on the card now. */
  facts: Facts;
  /** The engine is still looking at the last change. */
  looking: boolean;
  /** `facts` are the engine's own for the edited call. */
  fresh: boolean;
  error?: EngineError;
  retry?: () => void;
};

// What a connected tool may do can change while its edited call is being read.
const ACCESS = ["mcp_servers", "policies"];

export function useEdited(a: Approval, input: Record<string, unknown>, edited: boolean): Looked {
  const [settled, setSettled] = useState(input);
  useEffect(() => {
    const t = setTimeout(() => setSettled(input), 250);
    return () => clearTimeout(t);
  }, [input]);
  const can = useHas("approvals.preview");
  const asks = can && edited && a.state === "pending";
  const look = useOp(
    "approvals.preview",
    { id: a.id, input: settled },
    { enabled: asks, topics: a.tool.startsWith("mcp.") ? ACCESS : undefined },
  );
  if (!edited) return { facts: a.facts, looking: false, fresh: false };
  // Never show the previous edit's refusal while the next edit is still settling.
  const current = asks && settled === input;
  const error = current && look.error ? look.error : undefined;
  const fresh = current && !error ? look.data : undefined;
  return {
    // The old price and name say nothing about the new call.
    facts: fresh ?? { ...a.facts, amount: undefined },
    looking: asks && !fresh && !error,
    error,
    retry: error && error.code !== "invalid_input" ? () => void look.refetch() : undefined,
    fresh: Boolean(fresh),
  };
}
