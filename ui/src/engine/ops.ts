/** Every operation the UI may call, as the engine generates them. */
import type { Ops as GeneratedOps } from "@/contracts";
import type { CalendarReminderOps } from "@/features/calendar/reminder-types";

// Prefer the engine-generated entries once the contracts are refreshed.
export type Ops = GeneratedOps & Omit<CalendarReminderOps, keyof GeneratedOps>;
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
