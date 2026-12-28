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

declare module "@/contracts" {
  interface Ops extends MemberMemoryOperations {}
}

export const isMemberChat = (chat?: Conversation) =>
  chat?.kind === "direct" && chat.origin?.startsWith("model-client:member:") === true;

export const memberMemoryOps = [
  "conversations.member_memories",
  "conversations.save_member_memory",
  "conversations.forget_member_memory",
] as const;
