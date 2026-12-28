import type { McpServer } from "@/contracts";
import { destinations } from "./catalog";
import { maxPluginBytes, pluginPlan, type PluginPlan, type PluginProblem } from "./plugin-file";

export type Skip = PluginProblem | "same" | "conflict";
export type Folder = { plans: PluginPlan[]; skipped: Map<Skip, number> };
export type Scan = Folder | "large" | "empty";

// Use the same comparison as the engine's duplicate check. Preserve the exact
// path in the preview and the submitted plan. A different path is a new tool.
const address = (url: string) => url.replace(/\/+$/, "");
export function sameAddress(a: string, b: string) {
  try {
    return address(new URL(a).href) === address(new URL(b).href);
  } catch {
    return false;
  }
}
export function previous(servers: McpServer[], plan: Pick<PluginPlan, "url">) {
  return servers.find((s) => {
    if (s.state === "removed" || s.account_of || s.transport.kind !== "http") return false;
    return sameAddress(s.transport.url, plan.url);
  });
}

// Names only come from presets with the exact same address. Do not use file
// names, folder names, provider labels, icons or suggested login destinations.
export const preset = (plan: PluginPlan) => destinations.find((item) => item.url === plan.url);

type Entry = Pick<File, "name" | "size" | "text">;
export async function scanPlugins(input: ArrayLike<Entry>, signal: AbortSignal): Promise<Scan | undefined> {
  if (input.length > 4096) return "large";
  const files = Array.from(input).filter((f) => f.name.toLowerCase() === "plugin.json");
  if (!files.length) return "empty";
  if (
    files.length > 512 ||
    files.reduce((sum, f) => sum + (f.size <= maxPluginBytes ? f.size : 0), 0) > 8 * 1024 * 1024
  )
    return "large";
  const skipped = new Map<Skip, number>();
  const groups = new Map<string, PluginPlan[]>();
  const skip = (why: Skip, count = 1) => skipped.set(why, (skipped.get(why) ?? 0) + count);
  async function parse(file: Entry) {
    if (file.size > maxPluginBytes) return "size" as const;
    try {
      return pluginPlan(await file.text());
    } catch {
      return "format" as const;
    }
  }
  for (let i = 0; i < files.length; i += 6) {
    if (signal.aborted) return;
    const results = await Promise.all(files.slice(i, i + 6).map(parse));
    if (signal.aborted) return;
    for (const result of results) {
      if (typeof result === "string") {
        skip(result);
        continue;
      }
      const id = address(result.url);
      const group = groups.get(id) ?? [];
      group.push(result);
      groups.set(id, group);
    }
  }
  const plans: PluginPlan[] = [];
  for (const entries of groups.values()) {
    const first = entries[0]!;
    // If plans disagree, never pick the first or the last file implicitly.
    if (entries.some((p) => JSON.stringify(p) !== JSON.stringify(first))) {
      skip("conflict", entries.length);
      continue;
    }
    if (entries.length > 1) skip("same", entries.length - 1);
    plans.push(first);
  }
  const name = (plan: PluginPlan) => preset(plan)?.name ?? plan.host;
  plans.sort((a, b) => name(a).localeCompare(name(b)) || a.url.localeCompare(b.url));
  return { plans, skipped };
}
