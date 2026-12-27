export type DigestSender = {
  sender_id: string;
  name: string;
  revision: string;
  hours: number | null;
  count_unread: boolean;
};

export type RoomDigestOps = {
  "conversations.digest_senders": { input: { id: string }; output: DigestSender[] };
  "conversations.set_digest": {
    input: Omit<DigestSender, "name"> & { conversation_id: string };
    output: { ok: true };
  };
  "messages.digest_entries": {
    input: { id: string };
    output: { message_id: string; conversation_id: string; excerpt: string }[];
  };
};

export type RoomDigestPart = { type: "room_digest"; sender_name: string; count: number };
export type AutomatedUpdatePart = { type: "automated_update"; sender_name: string; text: string };
