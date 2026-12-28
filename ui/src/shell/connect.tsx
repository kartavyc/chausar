import { chooseServer, serverLabel } from "@/shell/server-choice";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { PrivateNetwork } from "./private-network";
import { Join } from "./join";
/** The screen before there is an engine to talk to, or when it does not know this device. */
import { InstallApp } from "./install";
import { useState } from "react";
import { type Server, removeServer, servers, takeLink, takePairLink } from "@/engine/servers";
import { t } from "@/i18n";
import { Logo } from "@/kit/logo";
import { Button } from "@/kit/button";
import { Field, Input } from "@/kit/field";
import { List, Row } from "@/kit/list";
import { useStore } from "@/kit/store";

export function ConnectScreen({ denied }: { denied?: Server & { message: string; incompatible?: boolean } }) {
  const desktop = !!window.__CHAUSAR__;
  const { servers: known } = useStore(servers);
  const [text, setText] = useState("");
  const [joining, setJoining] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const restricted = usePrivateOnly();
  const others = known.filter((s) => s.id !== denied?.id && canConnect(s.url));
  const submit = () => {
    const typed = text.trim();
    // A code from "Add a device". The engine's own page trades it for this device's key.
    const code = /^[a-z0-9]{4}-?[a-z0-9]{4}$/i.exec(typed)?.[0];
    if (code) return window.location.assign(`${window.location.origin}/pair#code=${code.toUpperCase()}`);
    try {
      const url = new URL(typed);
      if (takePairLink(url) || takeLink(typed)) return;
      setError(t("That link has no key in it. Copy the whole link, including the part after #."));
    } catch {
      setError(t("That is not a code or a link. A code looks like 4ZQE-WSVK."));
    }
  };
  return (
    <main className="mx-auto flex min-h-full max-w-md flex-col justify-center px-6 py-6">
      <Logo size={36} className="mb-6" />
      {denied?.incompatible ? (
        <>
          <h1 className="text-xl font-semibold">{serverLabel(denied)}</h1>
          <p role="alert" className="mt-2 text-fg2">
            {denied.message}
          </p>
          <Button className="mt-4" onClick={() => window.location.reload()}>
            {t("Try again")}
          </Button>
        </>
      ) : (
        <>
          <h1 className="text-xl font-semibold">
            {denied
              ? t("{name} does not know this device", { name: serverLabel(denied) })
              : t("Connect this device")}
          </h1>
          <p className="mt-1.5 text-fg2">
            {desktop
              ? t(
                  "Ask the owner of the computer you want to join for a one-time invitation link. You can review access before joining.",
                )
              : t(
                  "Where Chausar is already open, go to Settings, Phones and computers, and press Add a device.",
                )}
          </p>
          {desktop ? (
            <>
              {denied && (
                <p className="mt-2 text-sm text-fg2">
                  {denied.login
                    ? t("Forget this login and use a new invitation. Your other logins will stay here.")
                    : t("To reconnect to {name}, forget this server here first, then use a new invitation.", {
                        name: serverLabel(denied),
                      })}
                </p>
              )}
              <Button kind="primary" size="lg" className="mt-6" onClick={() => setJoining(true)}>
                {t("Join by invitation")}
              </Button>
              {joining && <Join onClose={() => setJoining(false)} />}
            </>
          ) : (
            <form
              className="mt-6 flex flex-col gap-3"
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <Field label={t("Code or link")} error={error}>
                <Input
                  autoFocus
                  value={text}
                  placeholder="4ZQE-WSVK"
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(e) => {
                    setText(e.target.value);
                    setError(null);
                  }}
                />
              </Field>
              <Button kind="primary" size="lg" type="submit" why={!text.trim() && t("Type the code first")}>
                {t("Connect")}
              </Button>
            </form>
          )}
          <div className="mt-4">
            <InstallApp compact />
          </div>
        </>
      )}
      {desktop && (
        <div className="mt-5">
          {restricted && known.some((s) => !canConnect(s.url)) && (
            <p role="status" className="mb-3">
              {t("Some saved logins are blocked by your private address setting.")}
            </p>
          )}
          <PrivateNetwork />
        </div>
      )}
      {others.length > 0 && (
        <section className="mt-8">
          <h2 className="text-sm text-mute">{t("Or open")}</h2>
          <List>
            {others.map((s) => (
              <Row key={s.id} title={serverLabel(s)} sub={s.url} onOpen={() => chooseServer(s)} />
            ))}
          </List>
        </section>
      )}
      {denied && !denied.incompatible && (
        <Button kind="ghost" className="mt-4 self-start" onClick={() => removeServer(denied)}>
          {denied.login ? t("Forget login") : t("Forget this server")}
        </Button>
      )}
    </main>
  );
}
