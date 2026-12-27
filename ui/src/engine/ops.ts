/** Every operation the UI may call, as the engine generates them. */
import type { Ops } from "@/contracts";

export type {
  Ops,
  ChatHandoff as ChatBrowserHandoff,
  DeviceTimezoneChange,
  LegacyErasureRecord,
  TimezoneReview,
} from "@/contracts";
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
