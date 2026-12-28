import { useState } from "react";
import type { Input } from "@/contracts";
import { useHas, useOp } from "@/engine";
import type { VoiceTarget } from "./voice-call";
import { base64, LONGEST, RATE, useLatest, waveFromPCM } from "./voice";

export type VoiceClip = Pick<Input<"voice.send_message">, "audio" | "recipient">;
type Recipient = VoiceClip["recipient"];

// Never persist consent. A different client on the same named account needs a fresh choice.
export function useVoiceSharing(target: VoiceTarget, owner: boolean) {
  const room = target.conversationId;
  const agent = target.recipients.length === 1 ? target.recipients[0]?.id : undefined;
  const enabled = useHas("voice.send_message") && owner && !!agent;
  const query = useOp(
    "voice.chat_target",
    { agent_id: agent ?? "", conversation_id: room, choice: room ? undefined : target.choice },
    { enabled, topics: ["agents", "conversations", "providers"] },
  );
  const available = enabled && !query.error && query.data?.agent_id === agent ? query.data : null;
  const [selected, choose] = useState<Recipient>();
  const approved =
    selected &&
    available &&
    selected.agent_id === available.agent_id &&
    selected.provider_id === available.provider_id &&
    selected.provider_name === available.provider_name &&
    selected.client_id === available.client_id &&
    selected.model === available.model
      ? selected
      : undefined;
  if (selected && !approved) choose(undefined);
  return { available, approved, choose, permission: useLatest(approved) };
}

// Merge only the accepted speech segments of a completed sentence. Never send a
// partial clip if it exceeded the same two-minute limit as a single utterance.
export class VoiceSegments {
  private pcm: Blob[] = [];
  private size = 0;

  add(blob: Blob) {
    this.size += blob.size - 44;
    if (this.size <= LONGEST * RATE * 2) this.pcm.push(blob.slice(44));
    else this.pcm = [];
  }

  async finish(recipient: Recipient): Promise<VoiceClip | undefined> {
    if (!this.pcm.length) return;
    return { recipient, audio: await base64(waveFromPCM(new Blob(this.pcm))) };
  }
}
