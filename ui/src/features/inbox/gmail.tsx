import { useState } from "react";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { useOwner } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { SignIn } from "@/features/connections/connector-panel";
import { GmailSync } from "@/features/connections/gmail-sync";

export function GmailEntry({ close }: { close?: () => void }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const can = useHasAll(["connectors.list", "connections.start", "connections.finish"]);
  if (!owner || !can) return null;
  return <Entry key={ws.id} close={close} />;
}

function Entry({ close }: { close?: () => void }) {
  const [starting, setStarting] = useState(false);
  const list = useOp("connectors.list", {}, { topics: ["connections"] });
  const card = list.data?.connectors.find((x) => x.id === "gmail");
  if (!card || list.error) return null;
  const usesOtherChannel = list.data?.connectors.some(
    (c) =>
      ["mail", "outlook", "telegram", "whatsapp", "slack", "discord", "facebook_page", "instagram"].includes(
        c.id,
      ) && c.connected,
  );
  return (
    <>
      <GmailSync
        card={card}
        empty={!close && usesOtherChannel}
        setup={() => setStarting(true)}
        manage={() => {
          close?.();
          openPanel("connector", "gmail");
        }}
      />
      {starting && <SignIn c={card} initial={null} onClose={() => setStarting(false)} />}
    </>
  );
}
