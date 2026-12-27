import { useState } from "react";
import { asError, type EngineError, useCall } from "@/engine";
import { language, t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input } from "@/kit";

export const fullNumber = (value: string) => /^\+[1-9]\d{7,14}$/.test(value);

function IncomingSetup() {
  const voice =
    language() === "hi" ? 'language="hi-IN" voice="Polly.Aditi"' : 'language="en-US" voice="Polly.Joanna"';
  const greeting = t("Thank you for calling. Please wait for an automated reply. This line cannot hear you.");
  const goodbye = t("No reply is available right now. Goodbye.");
  return (
    <div className="flex flex-col gap-2 text-sm text-fg2">
      <p>
        {t(
          "In Twilio Console, create a TwiML Bin with these words. On this number, select it under A call comes in and save.",
        )}
      </p>
      <pre className="rounded-md bg-hover p-2 whitespace-pre-wrap wrap-anywhere select-text">
        {`<Response>\n  <Say ${voice}>${greeting}</Say>\n  <Pause length="40"/>\n  <Say ${voice}>${goodbye}</Say>\n  <Hangup/>\n</Response>`}
      </pre>
      <p>
        {t(
          "Twilio answers and charges for incoming calls even when Chausar is closed. Change the route in Twilio to stop answering.",
        )}
      </p>
    </div>
  );
}

export function PhoneSetup({ refresh }: { refresh: () => void }) {
  const call = useCall();
  const [account, setAccount] = useState("");
  const [number, setNumber] = useState("");
  const [incoming, setIncoming] = useState(false);
  const [busy, wait] = useState(false);
  const [error, fail] = useState<EngineError>();
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={async (e) => {
        e.preventDefault();
        if (busy) return;
        // Keep the token out of query and mutation caches.
        const token = e.currentTarget.elements.namedItem("auth_token") as HTMLInputElement;
        const auth_token = token.value.trim();
        token.value = "";
        wait(true);
        fail(undefined);
        try {
          await call("phone.connect", { account: account.trim(), number, incoming, auth_token });
          refresh();
        } catch (err) {
          fail(asError(err));
        } finally {
          wait(false);
        }
      }}
    >
      <p className="text-fg2">
        {t(
          "Use a dedicated Twilio account and a voice number you already own. Twilio charges for calls and speech. No number will be purchased.",
        )}
      </p>
      <Field label={t("Account SID")}>
        <Input
          value={account}
          onChange={(e) => setAccount(e.target.value)}
          required
          disabled={busy}
          autoComplete="off"
        />
      </Field>
      <Field label={t("Twilio auth token")} hint={t("Saved in the vault on this engine.")}>
        <Input name="auth_token" type="password" autoComplete="new-password" required disabled={busy} />
      </Field>
      <Field
        label={t("Twilio number")}
        hint={t("Start with + and the country code. Use digits without spaces.")}
      >
        <Input
          type="tel"
          required
          value={number}
          onChange={(e) => setNumber(e.target.value.trim())}
          disabled={busy}
        />
      </Field>
      <Checkbox
        checked={incoming}
        onChange={setIncoming}
        label={t("Show incoming calls and let me reply on the line")}
        disabled={busy}
      />
      {incoming && <IncomingSetup />}
      {error && <ErrorNote error={error} />}
      <Button
        className="self-start"
        kind="primary"
        type="submit"
        busy={busy}
        disabled={!fullNumber(number) || !account.trim()}
      >
        {t("Verify and connect")}
      </Button>
    </form>
  );
}
