/** Every operation the UI may call, as the engine generates them. */
import type { Ops as EngineOps } from "@/contracts";

export type DeviceTimezoneChange = { from: string; to: string };
export type TimezoneReview = {
  revision: string;
  schedules: { id: string; title: string; before: number; after: number }[];
};

export type ChatBrowserHandoff = {
  tab: string;
  request: string;
  state: "agent" | "asked" | "person" | "closed";
  live: boolean;
  clear_checkout: boolean;
};
type BrowserHandoffMatch = { conversation_id: string; request: string };
type BrowserHandoffInput = { tab: string; handoff?: BrowserHandoffMatch };

export type LegacyErasureRecord = { record: string; archived_at: number };

/** Operations and fields awaiting generated engine contracts. */
export type Ops = EngineOps & {
  "browser.chat_handoffs": {
    input: { conversation_id: string };
    output: ChatBrowserHandoff[];
  };
  "browser.select_tab": { input: BrowserHandoffInput; output: unknown };
  "browser.take": { input: BrowserHandoffInput; output: EngineOps["browser.take"]["output"] };
  "browser.hand_back": {
    input: BrowserHandoffInput & EngineOps["browser.hand_back"]["input"];
    output: EngineOps["browser.hand_back"]["output"];
  };
  "routines.week": {
    input: { device_timezone_change?: DeviceTimezoneChange };
    output: { timezone_review?: TimezoneReview | null };
  };
  "routines.move_timezone": {
    input: { change: DeviceTimezoneChange; revision: string };
    output: number;
  };
  "playbooks.list_departing_client_erasures": {
    input: { before?: number | null };
    output: { records: LegacyErasureRecord[]; next?: number | null };
  };
  "playbooks.finish_departing_client_erasure": {
    input: { record: string; archived_at?: number | null };
    output: { removed: boolean };
  };
};
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
