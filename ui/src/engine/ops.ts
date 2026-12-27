/** Every operation the UI may call, as the engine generates them. */
import type { Done, Ops as Contracts } from "@/contracts";
import type { BackgroundReviewOps } from "./background-review-ops";

// Keep the device settings usable before the Rust contracts are regenerated.
export type AgentAccessLevel = "none" | "view" | "chat" | "manage";
export type AgentAssignments = Partial<Record<string, AgentAccessLevel>>;
type GeneratedOps = Contracts & {
  "devices.set_agents": {
    input: { id: string; workspace_id: string; agents: AgentAssignments | null };
    output: Done;
  };
};

export type Ops = GeneratedOps & BackgroundReviewOps;
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
