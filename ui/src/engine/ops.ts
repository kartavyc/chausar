/** Every operation the UI may call, as the engine generates them. */
import type { Ops as EngineOps } from "@/contracts";

export type {
  ChatHandoff as ChatBrowserHandoff,
  DeviceTimezoneChange,
  LegacyErasureRecord,
  TimezoneReview,
} from "@/contracts";
import type { SupervisedBrowserOps } from "@/features/browser/supervised-contract";
export type Ops = EngineOps & SupervisedBrowserOps;
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
