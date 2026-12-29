import { useEffect } from "react";
import type { UseQueryResult } from "@tanstack/react-query";
import type {
  ById,
  ChannelMemories,
  Conversation,
  ForgetChannelMemory,
  SaveChannelMemory,
} from "@/contracts";

type MemberMemoryOperations = {
  "conversations.open_member_chat": { input: ById; output: ById };
  "conversations.member_memories": { input: ById; output: ChannelMemories };
  "conversations.save_member_memory": { input: SaveChannelMemory; output: ChannelMemories };
  "conversations.forget_member_memory": { input: ForgetChannelMemory; output: ChannelMemories };
};

export const isMemberChat = (chat?: Conversation) =>
  chat?.kind === "direct" && chat.origin?.startsWith("model-client:member:") === true;

export const memberMemoryOps = [
  "conversations.member_memories",
  "conversations.save_member_memory",
  "conversations.forget_member_memory",
] as const;

export const memberThreadOps = [
  "conversations.start_member_thread",
  "conversations.member_threads",
  "conversations.member_thread_source",
] as const;

type MemberThread = {
  id: string;
  title: string;
  state: Conversation["state"];
  is_default: boolean;
  follow_up: boolean;
};
type MemberThreadOperations = {
  "conversations.start_member_thread": {
    input: {
      agent_id: string;
      title: string;
      source?: { room_id: string; message_id: string; expected_updated_at: number } | null;
    };
    output: ById;
  };
  "conversations.member_threads": { input: ById; output: MemberThread[] };
  "conversations.member_thread_source": {
    input: ById;
    output: {
      is_default: boolean;
      follow_up: boolean;
      room_id?: string | null;
      message_id?: string | null;
    };
  };
};

declare module "@/contracts" {
  interface Ops extends MemberMemoryOperations, MemberThreadOperations {}
}

// Ordinary queries stay fresh until an event. A lost reader grant can itself
// prevent the event from reaching this device. Check before showing cached data.
export function useCheckingPrivateAccess(
  enabled: boolean,
  { data, isFetchedAfterMount, refetch }: Pick<UseQueryResult, "data" | "isFetchedAfterMount" | "refetch">,
) {
  const checking = enabled && data !== undefined && !isFetchedAfterMount;
  useEffect(() => {
    if (checking) void refetch({ cancelRefetch: false });
  }, [checking, refetch]);
  return checking;
}
