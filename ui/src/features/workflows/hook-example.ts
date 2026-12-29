import type { HookCheck, HookFilter } from "@/contracts";

const bytes = (s: string) => new TextEncoder().encode(s).length;

export function filterNumber(text: string) {
  if (!/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(text)) return;
  const n = Number(text);
  if (Math.abs(n) <= Number.MAX_SAFE_INTEGER) return n;
}

function keys(path: string) {
  if (bytes(path) > 256) return;
  if (!path.startsWith("/")) {
    if (/^[a-zA-Z0-9_-]+(\.[a-zA-Z0-9_-]+)*$/.test(path)) return path.split(".");
    return;
  }
  if (/~(?![01])|\p{Cc}/u.test(path)) return;
  return path
    .slice(1)
    .split("/")
    .map((s) => s.replaceAll("~1", "/").replaceAll("~0", "~"));
}

// Keep arbitrary field names as data. Even "__proto__" is an ordinary key here.
type Fields = Record<string, unknown>;
const fields = (): Fields => Object.create(null);

const checks = ["workflow_run", "workflow_job", "check_run", "check_suite"];
const events = [
  ...checks,
  "pull_request",
  "pull_request_review",
  "pull_request_review_comment",
  "issues",
  "issue_comment",
  "push",
  "create",
  "delete",
  "deployment",
  "deployment_status",
  "status",
];
const aliases = ["event", "repository", "from", "pull_request", "branch", "workflow", "trigger", "result"];

// A body signature can also protect ordinary JSON. Only suggest GitHub for recognizable
// events or fields. The engine decides the actual match from the edited body.
function githubExample(root: Fields, rules: HookFilter[], add: (path: string, value: unknown) => void) {
  const named = new Map(rules.filter((r) => aliases.includes(r.path)).map((r) => [r.path, r.equals]));
  const text = (key: string, fallback: string) => {
    const value = named.get(key);
    return typeof value === "string" ? value : fallback;
  };
  const event = text("event", "");
  const nested = (key: string) => root[key] !== null && typeof root[key] === "object";
  function infer() {
    if (events.includes(event)) return event;
    const check = checks.find(nested);
    if (check) return check;
    if (nested("pull_request"))
      return nested("review")
        ? "pull_request_review"
        : nested("comment")
          ? "pull_request_review_comment"
          : "pull_request";
    if (nested("issue")) return nested("comment") ? "issue_comment" : "issues";
    if (event || "type" in root) return;
    if (named.has("workflow") || named.has("trigger") || named.has("result")) return "workflow_run";
    if (named.has("pull_request")) return "pull_request";
    if (named.has("branch")) return "push";
    if (named.has("repository") || named.has("from") || nested("repository")) return "issues";
  }
  const kind = infer();
  if (!kind) return false;
  // Alias names describe views of signed fields. Pointers and dotted paths stay literal.
  for (const key of named.keys()) delete root[key];
  const repo = text("repository", "sample/shop");
  const branch = text("branch", "main");
  const number = Number(named.get("pull_request"));
  const pr = Number.isSafeInteger(number) && number > 0 ? number : 42;
  add("repository.full_name", repo);
  add("sender.login", text("from", "jay"));
  if (kind.startsWith("pull_request")) {
    add("pull_request.number", pr);
    add("pull_request.head.ref", branch);
    if (kind === "pull_request_review") add("review.id", 101);
    if (kind.endsWith("_comment")) add("comment.id", 101);
    add(
      "action",
      kind === "pull_request" ? "opened" : kind === "pull_request_review" ? "submitted" : "created",
    );
  } else if (kind === "issues" || kind === "issue_comment") {
    add("issue.number", pr);
    if (kind === "issue_comment") {
      add("comment.id", 101);
      if (named.has("pull_request")) add("issue.pull_request", {});
    }
    add("action", kind === "issues" ? "opened" : "created");
  } else if (checks.includes(kind)) {
    add("action", "completed");
    add(kind + ".conclusion", text("result", "success"));
    const head = kind === "check_run" ? "check_run.check_suite" : kind;
    add(head + ".head_branch", branch);
    add(head + ".head_repository.full_name", repo);
    if (named.has("pull_request")) add(head + ".pull_requests.0.number", pr);
    const workflow = text("workflow", "Checks");
    if (kind === "workflow_run") {
      add(workflow.includes("/") ? "workflow_run.path" : "workflow_run.name", workflow);
      add("workflow_run.event", text("trigger", "push"));
    }
    if (kind === "workflow_job") add("workflow_job.workflow_name", workflow);
  } else if (kind === "status") {
    add("state", text("result", "success"));
    add("branches.0.name", branch);
  } else if (kind.startsWith("deployment")) {
    add("deployment.ref", branch);
    if (kind === "deployment_status") add("deployment_status.state", text("result", "success"));
  } else if (kind === "push") {
    add("ref", "refs/heads/" + branch);
    add("before", "abc123");
    add("after", "def456");
  } else {
    add("ref", branch);
    add("ref_type", "branch");
    if (kind === "create") add("master_branch", "main");
  }
  return true;
}

export function hookExample(rules: HookFilter[], check?: HookCheck) {
  if (rules.length > 16) return "";
  const root = fields();
  const objects = new Set<Fields>();
  function put(parts: string[], value: unknown, dotted: boolean) {
    const last = parts.pop()!;
    let at = root;
    for (const key of parts) {
      if (dotted) objects.add(at);
      if (!(key in at)) at[key] = fields();
      const child = at[key];
      if (child === null || typeof child !== "object") return false;
      at = child as Fields;
    }
    if (last in at) return false;
    if (dotted) objects.add(at);
    at[last] = value;
    return true;
  }

  for (const { path, equals } of rules) {
    const parts = keys(path);
    if (
      !parts ||
      (typeof equals === "string" && (!equals.trim() || bytes(equals) > 512)) ||
      (typeof equals === "number" && !(Math.abs(equals) <= Number.MAX_SAFE_INTEGER))
    )
      return "";
    if (!put(parts, equals, !path.startsWith("/"))) return "";
  }

  // Only show arrays for consecutive pointer indices. A numeric object key can be arbitrarily large.
  function arrayLike(value: Fields) {
    const names = Object.keys(value);
    return !objects.has(value) && names.length && names.every((name, i) => name === String(i));
  }
  const github =
    check === "body_signature" &&
    githubExample(root, rules, (path, value) => put(path.split("."), value, false));
  if (!github && !arrayLike(root)) {
    if (!("type" in root)) root.type = "order.created";
    if (!("data" in root)) root.data = { id: "example-1" };
  }
  return JSON.stringify(
    root,
    (_, value) => {
      if (value && typeof value === "object" && !Array.isArray(value) && arrayLike(value))
        return Object.values(value);
      return value;
    },
    2,
  );
}
