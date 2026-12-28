import { useHasAll } from "@/engine";
import { useOwner } from "@/shell/role";
import { instanceTransferOps } from "./targets";

export function useInstanceTransferAccess() {
  const owner = useOwner();
  const available = useHasAll(instanceTransferOps);
  return owner === true && available;
}
