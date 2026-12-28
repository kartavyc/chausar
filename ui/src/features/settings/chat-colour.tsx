import { useState } from "react";
import { type Output, useAction, useCurrentServer, useHas, useWorkspace } from "@/engine";
import { BubbleColourButton, BubbleColourEditor } from "@/features/agents/bubble-colour";
import { identityColour, usePeople } from "@/features/agents/use-agents";
import { useMemberChatColours } from "@/features/chat/member-colours";
import { t } from "@/i18n";
import { Avatar, ErrorNote, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { SettingTarget } from "./target";

type Preference = NonNullable<Output<"people.chat_colours">["own"]>;

export function MemberChatColourSetting() {
  const workspace = useWorkspace();
  const server = useCurrentServer();
  const has = useHas("people.set_chat_colour");
  const may = useMay("people.set_chat_colour");
  if (!has || !may || workspace.state !== "active") return null;
  return <ChatColourSetting key={JSON.stringify([server.id, workspace.id])} />;
}

function ChatColourSetting() {
  const query = useMemberChatColours();
  const { me, member } = usePeople();
  const [editing, edit] = useState<Preference>();
  const chosen = query.data?.own;
  const close = () => edit(undefined);
  const update = useAction("people.set_chat_colour", {
    quiet: true,
    onSuccess: () => {
      void query.refetch();
      close();
      toast(t("Saved"));
    },
  });
  const name = me?.device_id ? member(me.device_id) : t("Workspace owner");
  if (!chosen && !query.error) return null;
  return (
    <SettingTarget name="chat-colour">
      {chosen ? (
        <BubbleColourButton
          chosen={chosen.colour}
          label={t("Your chat colour")}
          open={() => {
            update.reset();
            edit(chosen);
          }}
        />
      ) : (
        query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      )}
      {chosen && editing && (
        <BubbleColourEditor
          before={editing.colour ?? ""}
          title={t("Your chat colour")}
          about={t("People in this workspace will see this colour on your messages.")}
          avatar={<Avatar name={name} color={identityColour(name)} size={28} />}
          name={name}
          example={t("I’ll bring the notes to our next meeting.")}
          stale={t("Your chat colour changed. Open it again before saving.")}
          changed={chosen.revision !== editing.revision}
          error={update.error}
          pending={update.isPending}
          save={(colour) =>
            update.mutate(
              { colour, revision: editing.revision },
              { onError: (error) => error.code === "conflict" && void query.refetch() },
            )
          }
          close={close}
        />
      )}
    </SettingTarget>
  );
}
