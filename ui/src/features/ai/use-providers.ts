import { useEffect, useRef } from "react";
import { type Provider, useAction, useHas, useOp } from "@/engine";

/** Every provider the engine knows. `look` asks it once to see what is on this computer now. */
export function useProviders(look = false) {
  const has = useHas("providers.list");
  const query = useOp("providers.list", {}, { enabled: has });
  const detect = useAction("providers.detect", {
    // Provider events are batched. Read the finished scan before declaring the list empty.
    onSuccess: async () => {
      await query.refetch();
    },
  });
  const { mutate } = detect;
  const looked = useRef(false);
  useEffect(() => {
    if (!look || !has || looked.current) return;
    looked.current = true;
    mutate({});
  }, [look, has, mutate]);
  const list: Provider[] = query.data ?? [];
  return {
    has,
    query,
    list,
    looking: detect.isPending || (look && (detect.isIdle || query.isPending)),
    error: query.error ?? detect.error,
    look: () => mutate({}),
  };
}
