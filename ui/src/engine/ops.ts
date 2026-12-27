/** Every operation the UI may call, as the engine generates them. */
import type { ById, Done, Ops as Contracts, TaskState } from "@/contracts";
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


// These operations are also present in the next generated engine contract.
type ChatFollowUp = {
  id: string;
  title: string;
  conversation_id: string;
  request_id: string;
  agent_id: string;
  state: "review" | "open" | "completed" | "dismissed";
  task_state: TaskState;
  post_id?: string | null;
};
export type Ops = GeneratedOps & BackgroundReviewOps & {
  "tasks.chat_follow_ups": {
    input: { offset?: number };
    output: { items: ChatFollowUp[]; more: boolean };
  };
  "tasks.track_chat_follow_up": { input: ById; output: Done };
  "tasks.dismiss_chat_follow_up": { input: ById; output: Done };
};
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
