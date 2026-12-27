import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Select, Textarea } from "@/kit";
import { Picture } from "./picture";
import { channelWords, local } from "./words";

const HOUR = 3_600_000;

/** Write a post. Without an account it goes on the list to post by hand. */
export function Write({ onClose }: { onClose: () => void }) {
  const channels = useOp("social.channels", {});
  const [channel, setChannel] = useState("facebook_page");
  const [account, setAccount] = useState("");
  const [text, setText] = useState("");
  const [alt, setAlt] = useState("");
  const [file, setFile] = useState("");
  const [url, setUrl] = useState("");
  const [at, setAt] = useState(() => local(Date.now() + 24 * HOUR));
  const [ad, setAd] = useState(false);
  const [ai, setAi] = useState(false);
  const make = useAction("social.schedule", { onSuccess: onClose });
  const list = channels.data?.channels ?? [];
  const here = list.find((c) => c.id === channel);
  const accounts = here?.accounts ?? [];
  const ms = new Date(at).getTime();
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Write a post")}
      about={t("Nothing is posted until you say yes to it.")}
      width="lg"
      actions={
        <>
          <Button onClick={onClose}>{t("Not now")}</Button>
          <Button
            kind="primary"
            busy={make.isPending}
            why={
              !text.trim() && !file.trim()
                ? t("Write the words or give a picture")
                : !Number.isFinite(ms)
                  ? t("Give a time")
                  : undefined
            }
            onClick={() =>
              make.mutate({
                channel,
                connection_id: account || undefined,
                file_id: file.trim() || undefined,
                text,
                alt_text: alt.trim() || undefined,
                public_url: url.trim() || undefined,
                ad,
                ai_made: ai,
                lines: [],
                due_at: ms,
              })
            }
          >
            {t("Save the post")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label={t("Where")}>
          <Select
            value={channel}
            onChange={(v) => {
              setChannel(v);
              setAccount("");
            }}
            options={list.map((c) => ({ value: c.id, label: c.name }))}
          />
        </Field>
        <Field label={t("Account")} hint={accounts.length === 0 ? channelWords(channel).says : undefined}>
          <Select
            value={account}
            onChange={setAccount}
            options={[
              { value: "", label: t("None: I will post it by hand") },
              ...accounts.map((a) => ({ value: a.id, label: a.client ? `${a.name}, ${a.client}` : a.name })),
            ]}
          />
        </Field>
        <Field label={t("Words")}>
          <Textarea value={text} onChange={(e) => setText(e.target.value)} />
        </Field>
        <Picture value={file} onChange={setFile} />
        <Field label={t("Picture description")} optional hint={t("For people who cannot see the picture.")}>
          <Input value={alt} onChange={(e) => setAlt(e.target.value)} />
        </Field>
        {channel === "instagram" && (
          <Field
            label={t("Picture web address")}
            optional
            hint={t(
              "Instagram only takes a picture from a public web address, and this computer has none. Put the picture on your own website and give its address, or post it by hand.",
            )}
          >
            <Input value={url} onChange={(e) => setUrl(e.target.value)} />
          </Field>
        )}
        <Field label={t("When")}>
          <Input type="datetime-local" value={at} onChange={(e) => setAt(e.target.value)} />
        </Field>
        <Checkbox checked={ad} onChange={setAd} label={t("It is an advert")} />
        <Checkbox checked={ai} onChange={setAi} label={t("The picture was made with AI")} />
      </div>
    </Dialog>
  );
}
