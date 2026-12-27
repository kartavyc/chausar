/** Every operation the UI may call, as the engine generates them. */
import type { Ops as EngineOps } from "@/contracts";

export type DeviceTimezoneChange = { from: string; to: string };
export type TimezoneReview = {
  revision: string;
  schedules: { id: string; title: string; before: number; after: number }[];
};

/** Time zone review fields while using the checked-in engine contracts. */
export type Ops = EngineOps & {
  "routines.week": {
    input: { device_timezone_change?: DeviceTimezoneChange };
    output: { timezone_review?: TimezoneReview | null };
  };
  "routines.move_timezone": {
    input: { change: DeviceTimezoneChange; revision: string };
    output: number;
  };
};
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
