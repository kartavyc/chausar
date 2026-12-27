import { createContext, type ReactNode, use, useLayoutEffect, useState } from "react";
import type { DirectPair, DirectPeople, DirectQuote } from "@/contracts";
import { useOp } from "@/engine";
import { useMay } from "@/shell/role";

export type DirectDraft = { text: string; reply?: DirectQuote; clientId: string };

class DraftMemory {
  private drafts = new Map<string, DirectDraft & { me: string }>();
  private resume?: DirectPair;
  // A sidebar pick can arrive while the direct message screen is already open.
  private onPick?: (pair: DirectPair) => void;

  listen(pick: (pair: DirectPair) => void) {
    this.onPick = pick;
    return () => {
      this.onPick = undefined;
    };
  }

  choose(pair: DirectPair) {
    if (this.onPick) this.onPick(pair);
    else this.opening(pair);
  }
  private watch: (needed: boolean) => void;
  constructor(watch: (needed: boolean) => void) {
    this.watch = watch;
  }

  read(pair: DirectPair) {
    const draft = this.drafts.get(pair.peer);
    return draft?.me === pair.me ? draft : undefined;
  }

  write(pair: DirectPair, draft: DirectDraft) {
    if (draft.text || draft.reply) this.drafts.set(pair.peer, { ...draft, me: pair.me });
    else this.drafts.delete(pair.peer);
    this.watch(this.drafts.size > 0 || !!this.resume);
  }

  sent(pair: DirectPair, clientId: string) {
    if (this.read(pair)?.clientId !== clientId) return;
    this.drafts.delete(pair.peer);
    this.watch(this.drafts.size > 0 || !!this.resume);
  }

  opening(pair?: DirectPair) {
    this.resume = pair;
    this.watch(this.drafts.size > 0 || !!pair);
  }

  restore(me: string) {
    return this.resume?.me === me ? this.resume.peer : "";
  }

  check(people?: DirectPeople) {
    const peers = new Set(people?.peers.map((p) => p.key));
    for (const [peer, draft] of this.drafts) {
      if (people?.me !== draft.me || !peers.has(peer)) this.drafts.delete(peer);
    }
    if (this.resume && (this.resume.me !== people?.me || !peers.has(this.resume.peer)))
      this.resume = undefined;
    this.watch(this.drafts.size > 0 || !!this.resume);
  }
}

const Drafts = createContext<DraftMemory | null>(null);

export function useDirectDrafts() {
  const drafts = use(Drafts);
  if (!drafts) throw Error("Missing direct message draft context");
  return drafts;
}

/** One window, one authenticated session, one workspace. Never put drafts,
 * recipient names or quoted text in browser storage or query data. The
 * workspace key and the server session both remount this provider. */
export function DirectDrafts({ children }: { children: ReactNode }) {
  const [watching, watch] = useState(false);
  const [memory] = useState(() => new DraftMemory(watch));
  const may = useMay("direct.send");
  const { data, error } = useOp(
    "direct.people",
    {},
    {
      enabled: watching && may,
      every: 15000,
      topics: ["devices", "workspaces"],
    },
  );
  useLayoutEffect(() => {
    if (!watching) return;
    if (!may || error?.code === "denied" || error?.code === "not_found") memory.check();
    else if (data && !error) memory.check(data);
  }, [may, data, error, watching, memory]);
  return <Drafts value={memory}>{children}</Drafts>;
}
