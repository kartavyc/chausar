import type { NoticeLine } from "@/contracts";

// Even the refreshed server response can only select these specific screens.
export function destination(n: Pick<NoticeLine, "path" | "kind" | "key">): string | undefined {
  if (n.kind === "ai_sign_in") {
    const id = /^\/settings\/ai\?provider=([a-zA-Z0-9_-]+)$/.exec(n.path)?.[1];
    return id && n.key === "ai-sign-in:" + id ? n.path : undefined;
  }
  if (n.kind === "routine_failed") {
    const id = /^\/workflows\/runs\/(wfr_[a-zA-Z0-9_-]+)$/.exec(n.path)?.[1];
    return id && n.key === "routine-failure:" + id ? n.path : undefined;
  }
  if (n.kind === "takeover")
    return /^handoff:[a-zA-Z0-9_-]+$/.test(n.key) && /^\/chat\/[a-zA-Z0-9_-]+$/.test(n.path)
      ? n.path
      : undefined;
  if (n.path === "/") return "/";
  if (n.kind === "watch" && n.path === "/settings/watching") return n.path;
  if (n.kind === "assigned") return "/work?focus=mine";
  if (n.kind === "needs_you") {
    const id = /^\/approvals\/([a-zA-Z0-9_-]+)$/.exec(n.path)?.[1];
    if (id && n.key === "approval:" + id) return "/approvals?panel=approval:" + id;
  }
  if (n.kind === "enquiries") {
    const id = /^\/\?enquiries=([a-zA-Z0-9_-]+)$/.exec(n.path)?.[1];
    if (id) return "/?panel=enquiries:" + id;
  }
  if (n.kind === "agent_help" || n.kind === "agent_done") {
    if (n.path === "/work") return "/work?focus=needs_help";
    if (/^\/chat\/[a-zA-Z0-9_-]+$/.test(n.path)) return n.path;
  }
}
