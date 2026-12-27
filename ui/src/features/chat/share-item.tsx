import { ArrowUpRight, LayoutDashboard, MessagesSquare } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { DirectLine, DirectPair } from "@/contracts";
import { useCall, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { useDirectDrafts } from "./direct-drafts";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";

/** Never turn words in a direct message into a link. Only an explicit click
 * resolves the precise pair and sequence against the current workspace. */
export function SharedItem({ line, pair }: { line: DirectLine; pair: DirectPair }) {
  if (!line.shared) return null;
  return <OpenItem pair={pair} seq={line.seq} message={line.shared === "message"} />;
}

function OpenItem({ pair, seq, message }: { pair: DirectPair; seq: number; message: boolean }) {
  const call = useCall();
  const memory = useDirectDrafts();
  const supported = useHas("direct.resolve");
  const may = useMay("direct.resolve");
  const ws = useWorkspace();
  const [busy, set] = useState(false);
  const [error, fail] = useState(false);
  const opening = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => opening.current?.abort(), [ws.id, pair, seq, call, may, supported]);
  const Icon = message ? MessagesSquare : LayoutDashboard;
  async function open() {
    if (opening.current) return;
    const check = new AbortController();
    opening.current = check;
    set(true);
    fail(false);
    try {
      const item = await call("direct.resolve", { pair, seq }, check.signal);
      if (check.signal.aborted) return;
      const visit = (route: string) => {
        memory.opening(pair);
        go(route);
      };
      if (message && item.kind === "message" && /^cnv_[a-z0-9-]+$/i.test(item.conversation_id)) {
        visit("/chat/" + item.conversation_id + "?message=" + encodeURIComponent(item.message_id));
      } else if (!message && item.kind === "dashboard" && /^dsh_[a-z0-9-]+$/i.test(item.dashboard_id)) {
        visit("/dashboards/" + item.dashboard_id + "?page=" + encodeURIComponent(item.page_id));
      } else fail(true);
    } catch {
      if (!check.signal.aborted) fail(true);
    } finally {
      opening.current = null;
      set(false);
    }
  }
  if (!supported || !may || ws.state !== "active" || ws.kind !== "business") return null;
  return (
    <div className="mb-2">
      <button
        type="button"
        onClick={() => void open()}
        disabled={busy}
        aria-busy={busy}
        className="flex w-full items-center gap-2 rounded-lg border border-line bg-surface px-3 py-2.5 text-left text-sm font-medium text-fg hover:bg-hover disabled:opacity-60"
      >
        <Icon size={16} className="shrink-0 text-accent-text" aria-hidden />
        <span className="grow">{message ? t("Open shared message") : t("Open dashboard page")}</span>
        <ArrowUpRight size={15} className="shrink-0 text-fg2" aria-hidden />
      </button>
      {error && (
        <p className="mt-2 text-xs text-fg2" role="alert">
          {t("Could not open this version. Check your connection or ask for a fresh link.")}
        </p>
      )}
    </div>
  );
}
