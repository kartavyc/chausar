import { KeyRound } from "lucide-react";
import { useState } from "react";
import type { Profile } from "@/contracts";
import { useAction, useCall, useHasAll, useCurrentServer, useOp, useStatus } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Switch,
  confirm,
  toast,
} from "@/kit";
import { BrowsingMemory } from "./memory";
import { Sites } from "./sites";
import { SupervisedProfiles } from "./supervised";
import { ProfileLabel, useTabProfiles } from "./profile-label";
import { BrowserContacts, SavedSignins } from "./saved-signins";
import { useMay, useOwner } from "@/shell/role";

const kindWords = {
  shared: () => t("Shared by all agents"),
  agent: () => t("One agent's own"),
  named: () => t("Made by you"),
  system: () => "",
} as const;

/** The browsers Chausar keeps, each with its own sign-ins. */
export function Profiles({ settings = false }: { settings?: boolean }) {
  const profiles = useTabProfiles();
  const list = profiles.query;
  const mayMake = useMay("browser.profile_create");
  const [making, setMaking] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <div className={settings ? "min-w-0" : "px-6 pb-10 pt-3 narrow:px-4"}>
      {settings && <BrowsingMemory />}
      <Section
        title={t("Browser profiles")}
        aside={
          mayMake && (
            <Button size="sm" onClick={() => setMaking(true)}>
              {t("New profile")}
            </Button>
          )
        }
      >
        <p className="mb-3 max-w-xl text-sm text-fg2">
          {t(
            "A profile is a browser of its own with its own sign-ins. Chausar never uses your own browser or its sign-ins.",
          )}
        </p>
        <Load
          query={list}
          empty={
            <Empty icon={KeyRound} title={t("No profiles yet")}>
              {t("One is made when an agent first uses the browser.")}
            </Empty>
          }
        >
          {(all) => (
            <List>
              {all.map((p) => (
                <Row
                  key={p.id}
                  title={
                    <ProfileLabel
                      id={p.id}
                      label={p.kind === "system" ? p.name : profiles.label(p.id)}
                      shared={p.kind === "shared"}
                    />
                  }
                  sub={`${kindWords[p.kind]()}${p.kind === "named" ? ` · ${(p.agents ?? []).length ? tn((p.agents ?? []).length, "1 agent may use it", "{n} agents may use it") : t("No agents may use it")}` : ""}`}
                  meta={
                    p.network_proxy
                      ? t("Company network")
                      : p.signed_in
                        ? t("Account precautions")
                        : t("Check by site")
                  }
                  onOpen={() => setEditing(p.id)}
                />
              ))}
            </List>
          )}
        </Load>
      </Section>
      <SupervisedProfiles />
      {making && <MakeProfile close={() => setMaking(false)} />}
      {editing && list.data?.find((p) => p.id === editing) && (
        <EditProfile profile={list.data.find((p) => p.id === editing)!} close={() => setEditing(null)} />
      )}
    </div>
  );
}

export function MakeProfile({ close, onMade }: { close: () => void; onMade?: (id: string) => void }) {
  const [name, setName] = useState("");
  const owner = useOwner();
  const server = useCurrentServer();
  const canRoute = useHasAll(["browser.profile_network"]);
  const here = server.url === window.__CHAUSAR__?.url || server.url === window.location.origin;
  const [proxy, setProxy] = useState("");
  const [company, setCompany] = useState(false);
  const made = (result: unknown) => {
    if (result && typeof result === "object" && "id" in result && typeof result.id === "string")
      onMade?.(result.id);
    toast(t("Profile made"));
    close();
  };
  const make = useAction("browser.profile_create", { onSuccess: made });
  const route = useAction("browser.profile_network", { onSuccess: made, quiet: true });
  const busy = route.isPending || make.isPending;
  const onHost = here && owner && canRoute;
  const required = !name.trim() || (company && (!onHost || !proxy.trim()));
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("New profile")}
      about={t("Sign in once here as a person, then choose which agents may use it.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="mkprofile" busy={busy} disabled={required}>
            {t("Make profile")}
          </Button>
        </>
      }
    >
      <form
        id="mkprofile"
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (required || busy) return;
          if (company) route.mutate({ name, proxy: proxy.trim() });
          else make.mutate({ name });
        }}
      >
        <Field label={t("Name")} error={make.error?.message}>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        {onHost && (
          <Switch
            checked={company}
            onChange={(on) => {
              setCompany(on);
              route.reset();
            }}
            label={t("Use a company network")}
            hint={t(
              "Only if your workplace provides a proxy for web browsing. This choice stays with this profile.",
            )}
          />
        )}
        {company && (
          <Field
            label={t("Proxy address")}
            error={route.error?.message}
            hint={t(
              "Use one trusted HTTPS address without a password. If the proxy is down, pages will stop loading.",
            )}
          >
            <Input
              value={proxy}
              autoComplete="off"
              placeholder="https://proxy.example.com:8443"
              onChange={(e) => {
                setProxy(e.target.value);
                if (route.error) route.reset();
              }}
            />
          </Field>
        )}
      </form>
    </Dialog>
  );
}

export function EditProfile({ profile: p, close }: { profile: Profile; close: () => void }) {
  const { team } = useAgents();
  const mayEdit = useMay("browser.profile_update");
  const mayAllow = useMay("browser.profile_agents");
  const mayForget = useMay("browser.profile_forget");
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const hostOwner = status.state === "online" && !me.error && me.data?.host_owner === true;
  const [name, setName] = useState(p.name);
  const update = useAction("browser.profile_update");
  const allow = useAction("browser.profile_agents");
  const forget = useAction("browser.profile_forget", {
    onSuccess: () => (toast(t("Profile forgotten")), close()),
  });
  const toggle = (id: string, on: boolean) =>
    allow.mutate({
      id: p.id,
      agents: on ? [...(p.agents ?? []), id] : (p.agents ?? []).filter((a) => a !== id),
    });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={p.name}
      width="md"
      actions={<Button onClick={close}>{t("Done")}</Button>}
    >
      <div className="flex flex-col gap-6">
        {p.network_proxy && (
          <div className="space-y-1 rounded-md border border-line p-3">
            <p className="font-medium">{t("Company network")}</p>
            <p className="break-all text-sm">{p.network_proxy}</p>
            <p className="text-sm text-fg2">
              {t("Web pages use this proxy. To change it, create a new profile with separate sign-ins.")}
            </p>
          </div>
        )}
        {mayEdit && p.kind !== "system" && (
          <form
            className="flex items-end gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (name.trim() && name.trim() !== p.name) update.mutate({ id: p.id, name });
            }}
          >
            <Field label={t("Name")} className="flex-1" error={update.error?.message}>
              <Input value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
            <Button type="submit" busy={update.isPending} disabled={!name.trim() || name.trim() === p.name}>
              {t("Rename")}
            </Button>
          </form>
        )}
        {mayEdit && (
          <Switch
            checked={!p.headless}
            onChange={(on) => update.mutate({ id: p.id, headless: !on })}
            label={t("Show the browser as a window")}
            hint={t("Useful for signing in. It restarts the profile's browser.")}
          />
        )}
        {p.kind === "named" ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 font-medium">{t("Agents that may use it")}</legend>
            {team.length === 0 && <p className="text-fg2">{t("There are no agents yet.")}</p>}
            {team.map((a) => (
              <Checkbox
                key={a.id}
                checked={(p.agents ?? []).includes(a.id)}
                disabled={!mayAllow || allow.isPending}
                onChange={(on) => toggle(a.id, on)}
                label={a.name}
              />
            ))}
          </fieldset>
        ) : (
          <p className="text-fg2">
            {p.kind === "shared"
              ? t("Every agent may use this one.")
              : t("Only its own agent uses this one.")}
          </p>
        )}
        <p className="text-sm text-fg2">
          {p.signed_in
            ? t(
                "Chausar treats every site as if you might be signed in. Open a site to check your account. You can review agent access below.",
              )
            : t("Chausar checks each site separately. Open the site to confirm which account is signed in.")}
        </p>
        <Sites profile={p.id} />
        <SavedSignins profile={p} />
        <BrowserContacts profile={p} />
        {hostOwner && <EmptyAgain profile={p} />}
        {hostOwner && mayForget && (
          <div>
            <Button
              kind="danger"
              busy={forget.isPending}
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Forget {name} and everything it is signed in to?", { name: p.name }),
                    about: [
                      t(
                        "Its sign-ins and saved pages are deleted for good. Downloads in Files and recordings are kept.",
                      ),
                      t("Saved sign-ins and contact profiles for this profile are also deleted."),
                    ].join(" "),
                    action: t("Forget it"),
                    danger: true,
                  })
                )
                  forget.mutate({ id: p.id });
              }}
            >
              {t("Forget this profile")}
            </Button>
          </div>
        )}
      </div>
    </Dialog>
  );
}

/** Deletes what the browser keeps, after saying what goes. */
function EmptyAgain({ profile: p }: { profile: Profile }) {
  const may = useMay("browser.profile_empty");
  const call = useCall();
  const empty = useAction("browser.profile_empty", { onSuccess: () => toast(t("It is empty again")) });
  if (!may) return null;
  return (
    <div>
      <Button
        busy={empty.isPending}
        onClick={async () => {
          const h = await call("browser.profile_holds", { id: p.id });
          const mb = Math.round(h.bytes / 1e6);
          const about = [
            h.sites.length
              ? t("Every sign-in goes, at {sites}.", { sites: h.sites.join(", ") })
              : t("No site keeps a sign-in in it."),
            t("Saved pages, storage and cache go: {mb} MB.", { mb }),
            t("Saved sign-ins and contact profiles for this profile are also deleted."),
            h.tabs ? tn(h.tabs, "1 open tab is closed.", "{n} open tabs are closed.") : "",
          ]
            .filter(Boolean)
            .join(" ");
          if (
            await confirm({
              title: t("Make {name} empty again?", { name: p.name }),
              about,
              action: t("Make it empty again"),
              danger: true,
            })
          )
            empty.mutate({ id: p.id });
        }}
      >
        {t("Make it empty again")}
      </Button>
    </div>
  );
}
