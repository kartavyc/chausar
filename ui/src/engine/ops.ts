/** Every operation the UI may call, as the engine generates them. */
import type { Ops as GeneratedOps } from "@/contracts";

type IncomingCall = {
  id: string;
  workspace_id: string;
  conversation_id: string;
  agent_id: string;
  agent_name: string;
  reason: string;
  remaining_ms: number;
};
type IncomingCallSetting = { enabled: boolean };

// Keep the desktop client usable with checked-in contracts made before these operations landed.
type IncomingCallOps = {
  "voice.incoming_calls": { input: Record<string, never>; output: IncomingCall | null };
  "voice.answer_call": { input: { id: string }; output: IncomingCall | null };
  "voice.decline_call": { input: { id: string }; output: boolean };
  "voice.incoming_call_setting": { input: Record<string, never>; output: IncomingCallSetting };
  "voice.configure_incoming_calls": { input: IncomingCallSetting; output: IncomingCallSetting };
};

export type Ops = GeneratedOps & Omit<IncomingCallOps, keyof GeneratedOps>;
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
