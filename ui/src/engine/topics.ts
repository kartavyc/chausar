/**
 * Which events make which answers stale. The rule is simple: `agents.list` depends on the topic
 * `agents`. Operations that read more than their own records are listed here, or say so at the call
 * with `useOp(op, input, { topics: [...] })`.
 */
const ALSO: Record<string, string[]> = {
  "people.list": ["devices"],
  "agents.list": ["runs", "messages", "queued_messages", "conversations", "tasks", "devices", "skills"],
  // The sidebar, search and Today share this read. Whichever reads last must
  // still hear a change of owner, next step, or stage for a candidate.
  "careers.candidates": ["careers_candidates"],
  "content.assets": ["content_assets"],
  "content.asset_get": ["content_assets"],
  permissions: ["policies"],
  "permissions.decisions": ["policies", "approvals"],
  "conversations.list": ["messages", "runs", "queued_messages"],
  "conversations.get": ["runs", "queued_messages"],
  "messages.queue": ["queued_messages"],
  "system.health": ["jobs", "approvals", "receipts"],
  "usage.summary": ["runs", "usage"],
  "objects.related": ["objects", "links"],
  money: ["objects", "money"],
  "dashboards.data": ["objects", "dashboards", "runs", "workflow_runs", "usage", "money", "tasks"],
  insights: ["objects", "insights"],
  "workflows.runs": ["workflows", "workflow_runs", "runs"],
  "routines.list": ["routines", "workflow_runs", "runs"],
  connectors: ["connections"],
  mcp: ["connections"],
  inbox: ["inbox", "messages"],
  market: ["packages", "installations"],
  playbooks: ["packages", "installations"],
  browser: ["browser", "tabs"],
  memory: ["memories"],
  // Facts, ways to earn and plans are told of under one topic.
  options: ["plans"],
  profile: ["plans"],
  "plans.week": ["tasks"],
};
/** Topics so broad that everything listens: the activity log itself. */
const EVERYTHING = new Set(["activity.list"]);

export function topicsFor(op: string): string[] | "all" {
  if (EVERYTHING.has(op)) return "all";
  const area = op.split(".")[0] ?? op;
  return [...new Set([area, ...(ALSO[area] ?? []), ...(ALSO[op] ?? [])])];
}

/** Does this event change the answer to a query with these topics? */
export function affects(topics: string[] | "all", event: { topic: string }): boolean {
  return topics === "all" || topics.includes(event.topic);
}
