import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DirectLine, DirectPair, DirectPeer } from "@/contracts";
import { asError, useCall } from "@/engine";

// The server marks a continuous prefix of received messages as read. Only a
// page ending at the directory's exact sequence can use that directory count.
function boundary(lines: DirectLine[] | undefined, peer: DirectPeer) {
  let missing = peer.unread;
  if (!missing || lines?.at(-1)?.seq !== peer.latest) return { missing: 0 };
  for (let i = lines.length - 1; i >= 0; --i) {
    const line = lines[i]!;
    if (!line.mine && --missing === 0) return { missing, divider: line.seq };
  }
  return { missing };
}

const focused = () => document.visibilityState === "visible" && document.hasFocus();
const atEnd = (el: HTMLElement) => el.scrollHeight - el.clientHeight - el.scrollTop < 12;

export function useDirectHistory(
  pair: DirectPair,
  peer: DirectPeer,
  active: boolean,
  refresh: () => Promise<unknown>,
) {
  const call = useCall();
  const [lines, setLines] = useState<DirectLine[]>();
  const [earlier, canGoBack] = useState(false);
  const [loading, busy] = useState(false);
  const [fault, fail] = useState<ReturnType<typeof asError>>();
  const [attempt, retry] = useState(0);
  const [bottom, atBottom] = useState(true);
  const scroll = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLDivElement>(null);
  const opening = useRef(true);
  const keep = useRef<{ row: HTMLElement; y: number } | null>(null);
  const following = useRef(true);
  const acknowledged = useRef(0);
  const latest = lines && (lines.at(-1)?.seq ?? 0);
  const first = lines?.[0]?.seq;
  const lastIncoming = lines?.findLast((l) => !l.mine)?.seq;
  const { divider, missing } = boundary(lines, peer);

  useEffect(() => {
    if (fault || (latest !== undefined && latest >= peer.latest)) return;
    const abort = new AbortController();
    void call("direct.page", { pair, after: latest }, abort.signal)
      .then((page) => {
        if (abort.signal.aborted) return;
        if (latest === undefined) canGoBack(page.more);
        setLines((old) => (old ? [...old, ...page.lines] : page.lines));
      })
      .catch((e) => {
        if (!abort.signal.aborted) fail(asError(e));
      });
    return () => abort.abort();
  }, [call, pair, latest, peer.latest, fault, attempt]);

  function scrolled() {
    const log = scroll.current;
    if (!log) return;
    following.current = atEnd(log);
    atBottom(following.current);
  }
  function jump() {
    const log = scroll.current;
    if (!log) return;
    log.focus({ preventScroll: true });
    log.scrollTop = log.scrollHeight;
    scrolled();
  }
  useLayoutEffect(() => {
    const log = scroll.current;
    if (!log || fault || latest !== peer.latest) return;
    const anchor = keep.current;
    if (anchor) {
      // Reading older history must not move the current line, even if new
      // messages arrived at the other end while the page was loading.
      log.scrollTop += anchor.row.getBoundingClientRect().top - anchor.y;
      keep.current = null;
    } else if (opening.current || following.current) {
      // Start at the first unread, including when returning from a hidden
      // tab. A long burst must not silently advance to its last message.
      if (missing) log.scrollTop = 0;
      else if (marker.current)
        log.scrollTop += marker.current.getBoundingClientRect().top - log.getBoundingClientRect().top - 12;
      else log.scrollTop = log.scrollHeight;
      opening.current = false;
    }
    scrolled();
  }, [lines, latest, peer.latest, divider, missing, fault]);

  useEffect(() => {
    if (
      !active ||
      !bottom ||
      !divider ||
      fault ||
      !lastIncoming ||
      latest !== peer.latest ||
      acknowledged.current >= lastIncoming
    )
      return;
    const log = scroll.current;
    if (!log || !focused() || !log.clientHeight || !atEnd(log)) return;
    acknowledged.current = lastIncoming;
    void call("direct.read", { pair, through: lastIncoming })
      .then(() => refresh())
      .catch((e) => {
        acknowledged.current = 0;
        fail(asError(e));
      });
  }, [call, pair, active, bottom, lastIncoming, latest, divider, peer.latest, refresh, fault]);

  async function previous() {
    if (!first || loading || fault) return;
    busy(true);
    try {
      const page = await call("direct.page", { pair, before: first });
      const el = scroll.current;
      const row = el?.querySelector<HTMLElement>("[data-direct-line]");
      if (missing) {
        // The reader explicitly asked for the beginning of their unread work.
        opening.current = true;
      } else if (row) {
        keep.current = { row, y: row.getBoundingClientRect().top };
      }
      if (document.activeElement === document.body || el?.contains(document.activeElement))
        el?.focus({ preventScroll: true });
      canGoBack(page.more);
      setLines((old) => [...page.lines, ...(old ?? [])]);
    } catch (e) {
      fail(asError(e));
    } finally {
      busy(false);
    }
  }
  return {
    lines,
    scroll,
    marker,
    divider,
    missing,
    previous,
    earlier,
    loading,
    fault,
    bottom,
    scrolled,
    jump,
    retry: () => {
      fail(undefined);
      retry((n) => n + 1);
    },
  };
}
