import type { Me } from "@/contracts";
import { dayReader } from "@/features/routines/week-days";
import { store } from "@/kit/store";

export type Topic = "pinned" | "unread" | "reply" | "meeting";
export type Options = {
  excluded: string[];
  remotes: string[];
  alerts: boolean;
  from: string;
  to: string;
};
export const defaults: Options = { excluded: [], remotes: [], alerts: false, from: "09:00", to: "18:00" };
export const choices = store<Record<string, Options>>("chausar.follow-ups.v1", {});

export function reader(me: Me) {
  if (me.role === "owner") return "owner";
  if (!me.device_id || !["member", "viewer"].includes(me.role)) throw new Error();
  return JSON.stringify([me.role, me.device_id]);
}

export function withinHours({ alerts, from, to }: Options, now: Date) {
  if (!alerts || !from || !to || from === to) return false;
  const at = [now.getHours(), now.getMinutes()].map((n) => String(n).padStart(2, "0")).join(":");
  return from < to ? at >= from && at < to : at >= from || at < to;
}

export type Decision = {
  id: string;
  ref: string;
  source?: string | null;
  topic?: Topic | null;
  item_at?: number | null;
  at: number;
  until: number | null;
};
export type Item = {
  topic: Topic;
  title: string;
  at: number;
  ends?: number;
  muted?: boolean;
  ref: string;
  source?: string;
  historyOnly?: boolean;
  evidence?: { id: string; connection?: string; revision: string };
};
export type Source = {
  id: string;
  name: string;
  remote?: string;
  available: boolean;
};
export type Space = {
  server: Source;
  workspace: string;
  name: string;
  zone: string;
  key: string;
  excluded?: string[];
  review?: { scope: string; day: number };
  contributors: { id: string; label: string }[];
  items: Item[];
  decisions: Decision[];
};
export type Row = { space: Space; item: Item; decision?: Decision };

export function lists(spaces: Space[], now: number) {
  const today: (Row & { rank: number })[] = [];
  const history: (Row & { decision: Decision })[] = [];
  for (const space of spaces) {
    const day = dayReader(space.zone);
    const date = day(now);
    const items = new Map(space.items.map((item) => [item.ref, item]));
    const sources = new Map(space.items.map((item) => [item.source, item]));
    const latest = new Map<string, Decision>();
    for (const decision of space.decisions) {
      if (!latest.has(decision.ref)) latest.set(decision.ref, decision);
      const item = decision.source ? sources.get(decision.source) : items.get(decision.ref);
      const topic = decision.topic ?? item?.topic;
      if (!item || !topic || space.excluded?.includes(topic)) continue;
      history.push({
        space,
        item: { ...item, ref: decision.ref, topic, at: decision.item_at ?? item.at },
        decision,
      });
    }
    for (const item of items.values()) {
      if (item.historyOnly) continue;
      const decision = latest.get(item.ref);
      if (decision && (decision.until === null || decision.until > date)) continue;
      const when = day(item.at);
      if (item.topic === "meeting") {
        if (when > date || !item.ends || item.ends <= now) continue;
      } else if (item.at > now) continue;
      const rank = item.topic === "pinned" ? 0 : item.topic === "meeting" ? 1 : when === date ? 2 : 3;
      today.push({ space, item, rank });
    }
  }
  today.sort(
    (a, b) =>
      a.rank - b.rank ||
      (a.rank === 1 ? a.item.at - b.item.at : b.item.at - a.item.at) ||
      a.space.key.localeCompare(b.space.key) ||
      a.item.ref.localeCompare(b.item.ref),
  );
  return {
    today: today.slice(0, 3),
    history: history.sort((a, b) => b.decision.at - a.decision.at).slice(0, 256),
  };
}
