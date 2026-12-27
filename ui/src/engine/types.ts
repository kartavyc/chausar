/**
 * Names for what the engine gives back, taken from the operations themselves so they stay right
 * whatever the generator calls them.
 */
import type { Input, Output } from "./ops";

export type Agent = Output<"agents.get">;
export type AgentCreate = Input<"agents.create">;
export type AgentUpdate = Input<"agents.update">;
export type AgentTemplate = Output<"agents.templates">[number];
export type Autonomy = NonNullable<Agent["autonomy"]>;

export type Conversation = Output<"conversations.get">;
export type ActiveRun = Conversation["active"][number];

export type Message = Output<"messages.get">;
export type Sender = Message["sender"];
export type Part = Message["parts"][number];
export type PartOf<T extends Part["type"]> = Extract<Part, { type: T }>;
export type FilePart = PartOf<"file">;
export type ToolPart = PartOf<"tool">;
export type QuestionPart = PartOf<"question">;
export type PlanStep = PartOf<"plan">["steps"][number];
export type CardKind = PartOf<"card">["kind"];
export type MessageHit = Output<"messages.search">[number];
export type QueuedMessage = Output<"messages.queue">[number];
export type SendMode = NonNullable<Input<"messages.send">["mode"]>;

export type Run = Output<"runs.get">;
export type RunState = Run["state"];
export type RunCall = Output<"runs.calls">[number];
export type Task = Output<"tasks.get">;
export type TaskState = Task["state"];
export type Memory = Output<"memory.list">[number];
export type Skill = Output<"skills.get">;

/** Live news on a conversation's channel. */
export type { DeltaSignal } from "@/contracts";
export type PartSignal = { message_id: string; index: number; part: Part };
export type RunSignal = { run_id: string; agent_id: string; state: RunState; step?: string | null };

export type Provider = Output<"providers.list">[number];
