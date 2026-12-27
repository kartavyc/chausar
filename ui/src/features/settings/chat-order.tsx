import { chatOrders, setChatOrder, useChatOrder, type ChatOrder } from "@/features/chat/chat-order";
import { useChatOrderSupport } from "@/features/chat/chat-pages";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";
import { SettingTarget } from "./target";

const labels = () =>
  ({
    recent: t("Recent activity"),
    created: t("Oldest created first"),
    unread_group: t("Separate unread group"),
    unread_first: t("Unread first"),
  }) satisfies Record<ChatOrder, string>;

export function ChatOrderSetting() {
  const order = useChatOrder();
  const options = labels();
  const { ready, supported } = useChatOrderSupport();
  return (
    <SettingTarget name="chat-order">
      <Field
        label={t("Sort chats")}
        hint={t(
          "Pinned chats stay first. This choice applies across workspaces in this app or browser profile.",
        )}
      >
        <Select
          className="w-fit max-w-full"
          value={order}
          onChange={setChatOrder}
          options={chatOrders.map((value) => ({ value, label: options[value] }))}
        />
        {ready && !supported && order !== "recent" && (
          <p className="text-sm text-mute" role="status">
            {t("This computer uses Recent activity until its engine supports the selected order.")}
          </p>
        )}
      </Field>
    </SettingTarget>
  );
}
