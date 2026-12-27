import type { Role } from "@/contracts";
import { type OpName, useOp } from "@/engine";

/** `people.me`. `may` and `workspaces` are typed here until contracts.ts carries them. */
type Me = { role: Role; may?: string[]; workspaces?: string[] };

function useMe(): Me | undefined {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return me.error ? undefined : (me.data as Me | undefined);
}

/** What the person at this device may do (`people.me`). Undefined until the engine answers. */
export function useRole(): Role | undefined {
  return useMe()?.role;
}

/**
 * Whether this device is the owner's. Until it is known this is undefined, and nothing is offered
 * that might fail. A teammate gets false, and screens show what is the owner's as text.
 */
export function useOwner(): boolean | undefined {
  const role = useRole();
  return role === undefined ? undefined : role === "owner";
}

/**
 * Whether this device may call an operation, as the engine answers it in `people.me`: the owner may
 * call everything, anyone else what is in `may`. False until it is known. One in the list can still
 * be refused for what a particular call would do (an agent's instructions changed, a budget raised):
 * screens check those themselves.
 */
export function may(me: Me | undefined, op: string): boolean {
  if (!me) return false;
  return me.role === "owner" || !me.may || me.may.includes(op);
}
export function useMay(op: OpName): boolean {
  return may(useMe(), op);
}
/** The same for several operations at once: `const can = useCan(); can("messages.pin")`. */
export function useCan(): (op: string) => boolean {
  const me = useMe();
  return (op) => may(me, op);
}
