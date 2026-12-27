import { AppMark } from "./app-mark";
import { useAppAccess } from "./app-access";
import { useDeferredValue, useState } from "react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Empty, List, Load, Page, Row, SearchField, Section, StateLabel, Status, Tag } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useQueryValue } from "@/shell/router";
import { MovedList } from "./moved";
import { Servers } from "./servers";
import { familiarFirst } from "./words";

export default function ConnectionsScreen() {
  // What the owner wants to do lives in the address, so a link can carry it.
  const [need, setNeed] = useQueryValue("need");
  const [tools, setTools] = useQueryValue("tools");
  const hasMcp = useHas("mcp.list");
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const access = useAppAccess();
  const [group, setGroup] = useState("");
  const groups = [
    { title: t("All apps"), ids: [] },
    {
      title: t("Mail and calendar"),
      ids: ["gmail", "gcal", "outlook", "outlook_calendar", "email", "google_calendar"],
    },
    {
      title: t("Messaging and social"),
      ids: [
        "teams",
        "whatsapp",
        "whatsapp_device",
        "telegram",
        "discord",
        "instagram",
        "facebook_page",
        "slack",
        "lark",
      ],
    },
    { title: t("Research and AI"), ids: ["monid", "exa", "firecrawl", "openai", "gemini"] },
    { title: t("Photo, video and voice"), ids: ["higgsfield", "fal", "replicate", "elevenlabs"] },
    { title: t("Payments"), ids: ["stripe", "razorpay"] },
  ];
  const asked = useDeferredValue(need ?? "");
  const list = useOp("connectors.list", asked.trim() ? { need: asked } : {});
  return (
    <Page
      title={t("Connections")}
      width="wide"
      actions={
        hasMcp ? (
          <Button onClick={() => setTools(tools ? null : "mcp")}>
            {tools ? t("All connections") : t("MCP tools")}
          </Button>
        ) : undefined
      }
      tools={
        <SearchField
          aria-label={t("What do you want to do?")}
          className="w-full max-w-xl"
          placeholder={t("What do you want to do? Such as: answer WhatsApp messages")}
          value={need ?? ""}
          onChange={(v) => setNeed(v || null)}
        />
      }
    >
      {tools && hasMcp ? (
        <Servers filter={asked.trim()} expanded />
      ) : (
        <>
          <MovedList className="mb-8" />
          {!asked.trim() && (
            <>
              <h2 className="text-2xl tracking-tight font-semibold">{t("Connect your apps")}</h2>
              <div className="mb-6 mt-4 flex flex-wrap gap-2">
                {groups.map(({ title, ids }) => {
                  const id = ids.join(" ");
                  return (
                    <button
                      key={title}
                      type="button"
                      aria-pressed={group === id}
                      onClick={() => setGroup(id)}
                      className="rounded-full border border-line-strong px-3 py-1.5 text-sm hover:bg-hover aria-pressed:border-selected aria-pressed:bg-selected aria-pressed:text-on-selected"
                    >
                      {title}
                    </button>
                  );
                })}
              </div>
            </>
          )}
          <Load
            query={list}
            empty={<Empty title={t("No connector does that yet")} />}
            isEmpty={(v) => v.connectors.length === 0}
          >
            {(v) => {
              const connected = v.connectors.filter((c) => c.connections.some((x) => x.state === "ready"));
              const pending = v.connectors.filter((c) => c.connections.some((x) => x.state !== "ready"));
              const matches = v.connectors.filter(
                (c) => c.connections.length === 0 && (!group || group.split(" ").includes(c.id)),
              );
              const inChat = matches.filter((c) => access.ready(c.id, servers.data ?? []));
              const rest = familiarFirst(matches.filter((c) => !inChat.includes(c)));
              return (
                <>
                  {v.recommendations.length > 0 && (
                    <Section title={t("Best for this")}>
                      <List>
                        {v.recommendations.map((r) => (
                          <Row
                            key={r.connector}
                            lead={<AppMark id={r.connector} />}
                            title={r.name}
                            stack
                            sub={`${said(r.reason)} ${said(r.cost)}`}
                            meta={
                              connected.some((c) => c.id === r.connector) ? (
                                <Status tone="done">{t("Connected")}</Status>
                              ) : !r.needs_account ? (
                                <Tag>{t("No account needed")}</Tag>
                              ) : null
                            }
                            onOpen={() => openPanel("connector", r.connector)}
                          />
                        ))}
                      </List>
                    </Section>
                  )}
                  {!asked.trim() &&
                    [pending, connected].map(
                      (items, i) =>
                        items.length > 0 && (
                          <Section key={i} title={i === 0 ? t("Finish setup") : t("Connected")}>
                            <List>
                              {items.map((c) => {
                                const accounts = c.connections.filter(
                                  (x) => (x.state === "ready") === (i === 1),
                                );
                                return (
                                  <Row
                                    key={c.id}
                                    lead={<AppMark id={c.id} />}
                                    title={c.name}
                                    stack
                                    sub={
                                      accounts
                                        .map((x) => x.account ?? x.label)
                                        .filter((name) => name !== c.name)
                                        .join(", ") || undefined
                                    }
                                    meta={
                                      i === 0 && accounts.every((x) => x.state === "signing_in") ? (
                                        <Tag>{t("Setup incomplete")}</Tag>
                                      ) : (
                                        <StateLabel state={worst(accounts.map((x) => x.state))} />
                                      )
                                    }
                                    onOpen={() => openPanel("connector", c.id)}
                                  />
                                );
                              })}
                            </List>
                          </Section>
                        ),
                    )}
                  {!asked.trim() && inChat.length > 0 && (
                    <Section title={t("Ready in chat")}>
                      <List>
                        {inChat.map((c) => (
                          <Row
                            key={c.id}
                            lead={<AppMark id={c.id} />}
                            title={c.name}
                            sub={t("Chat tools only")}
                            meta={<Status tone="done">{t("Connected")}</Status>}
                            onOpen={() => openPanel("connector", c.id)}
                          />
                        ))}
                      </List>
                    </Section>
                  )}
                  {(asked.trim() || rest.length > 0) && (
                    <Section title={asked.trim() ? t("Everything else") : t("Available")}>
                      <List className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,21rem),1fr))] gap-x-8 divide-y-0">
                        {(asked.trim()
                          ? v.connectors.filter((c) => !v.recommendations.some((r) => r.connector === c.id))
                          : rest
                        ).map((c) => (
                          <Row
                            key={c.id}
                            lead={<AppMark id={c.id} />}
                            title={c.name}
                            stack
                            sub={
                              <span className="block whitespace-normal text-pretty">{said(c.enables)}</span>
                            }
                            meta={
                              <>
                                {!c.needs_account && <Tag>{t("No account needed")}</Tag>}
                                {c.verification === "unverified" && <Tag>{t("Not fully checked")}</Tag>}
                                {c.verification === "untested" && <Tag>{t("Not tried yet")}</Tag>}
                              </>
                            }
                            onOpen={() => openPanel("connector", c.id)}
                          />
                        ))}
                      </List>
                    </Section>
                  )}
                </>
              );
            }}
          </Load>
          {hasMcp && <Servers filter={asked.trim()} />}
        </>
      )}
    </Page>
  );
}

const order = ["expired", "needs_attention", "signing_in", "new", "ready"];
function worst(states: string[]): string {
  return order.find((s) => states.includes(s)) ?? "ready";
}
