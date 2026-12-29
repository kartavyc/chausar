import { t } from "@/i18n";

export function channelName(channel: string) {
  if (channel === "telegram") return "Telegram";
  if (channel === "whatsapp") return "WhatsApp";
  if (channel === "slack") return "Slack";
  if (channel === "discord") return "Discord";
  if (channel === "gmail") return "Gmail";
  if (channel === "mail") return t("Email");
  if (channel === "outlook") return "Outlook";
  if (channel === "teams") return t("Microsoft Teams");
  if (channel === "whatsapp_device") return t("WhatsApp linked device");
  return channel === "linq" ? "Linq" : channel === "lark" ? "Feishu / Lark" : channel;
}
