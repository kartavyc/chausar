/** Every operation the UI may call, as the engine generates them. */
import type { Ops as GeneratedOps } from "@/contracts";
import type { TeamNameOps } from "./team-names";

export type Ops = GeneratedOps & TeamNameOps;
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
