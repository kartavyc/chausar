/**
 * Meera's way through the screens, from one sentence on Home to the first piece of work done. The
 * acceptance test walks it, and the pictures (tests/look/plans.spec.ts) stop at every screen of it.
 */
import { type Locator, type Page, expect } from "@playwright/test";
import { existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { type Language, words } from "./earning";
import type { Stage } from "./fixtures";

/** What a screen is called in the pictures, once it is ready to be looked at. */
export type Stop = (name: string) => Promise<void>;

/** The app's own words as the person sees them, put together from every area as the app does it. */
export async function inWords(l: Language): Promise<(text: string) => string> {
  if (l === "en") return (text) => text;
  const at = new URL("../../src/", import.meta.url);
  const areas = readdirSync(fileURLToPath(new URL("features/", at))).map((a) => `features/${a}/hi.ts`);
  const all: Record<string, string> = {};
  for (const file of ["i18n/hi.ts", ...areas]) {
    const url = new URL(file, at);
    if (existsSync(fileURLToPath(url)))
      Object.assign(all, ((await import(url.href)) as { hi: Record<string, string> }).hi);
  }
  return (text) => all[text] ?? text;
}

/** How she works the screens. */
export type Hands = {
  press(what: Locator): Promise<void>;
  write(where: Locator, text: string): Promise<void>;
};
export const mouse: Hands = { press: (what) => what.click(), write: (where, text) => where.fill(text) };
/** No mouse at all. What Tab, or the arrows in a menu, cannot reach is out of reach for some people. */
export const keyboard = (page: Page): Hands => {
  const reach = async (what: Locator) => {
    await expect(what).toBeVisible();
    const inMenu = (await what.getAttribute("role")) === "menuitem";
    const there = () => what.evaluate((el) => el === document.activeElement).catch(() => false);
    for (let i = 0; i < 160; i++) {
      if (await there()) return;
      await page.keyboard.press(inMenu ? "ArrowDown" : "Tab");
    }
    throw new Error(`Not reachable with the keyboard: ${what.toString()}`);
  };
  return {
    press: async (what) => {
      await reach(what);
      await page.keyboard.press("Enter");
    },
    write: async (where, text) => {
      await reach(where);
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.insertText(text);
    },
  };
};

/** Walks it all and says which plan came out. */
export async function story(
  page: Page,
  stage: Pick<Stage, "url" | "call">,
  { ws, language: l, hands = mouse }: { ws: string; language: Language; hands?: Hands },
  stop: Stop,
): Promise<string> {
  const w = words[l];
  const t = await inWords(l);
  const main = page.getByRole("main");
  const said = (text: string) => main.getByRole("article").getByText(text).last();
  const button = (name: string, within: Page | Locator = page) =>
    within.getByRole("button", { name: t(name), exact: true });
  /** What we know, the ways and the plan: buttons when there is room, one menu when there is not. */
  const beside = async (name: string) => {
    const one = button(name, main).first();
    const menu = button("Finding your work", main);
    await expect(one.or(menu).first()).toBeVisible();
    if (await menu.isVisible()) {
      await hands.press(menu);
      await hands.press(page.getByRole("menuitem", { name: t(name) }));
    } else await hands.press(one);
  };
  /** Sent with the button, since Enter is a new line on a phone. */
  const write = async (text: string) => {
    await hands.write(main.getByRole("textbox").last(), text);
    await hands.press(button("Send", main));
  };
  const panel = (name: string) => page.getByRole("heading", { name: t(name), exact: true }).last();
  const close = () => page.keyboard.press("Escape");

  // One sentence on Home, and one question back, not a form.
  await expect(main.getByText(t("Find out how I could earn more"))).toBeVisible();
  await stop("home-begin");
  await write(w.wants);
  await expect(said(w.asks)).toBeVisible({ timeout: 20_000 });
  await stop("first-question");
  await write(w.answers);
  await expect(said(w.found)).toBeVisible({ timeout: 60_000 });

  // What it took from her words, each with where it is from.
  await beside("What we know about you");
  await expect(panel("What we know about you")).toBeVisible();
  await stop("about");
  await close();

  // Three ways, the sums with half the customers beside them, and what speaks against each.
  await beside("Ways to earn");
  for (const title of w.ways) await expect(page.getByRole("heading", { name: title })).toBeVisible();
  await stop("ways");
  await hands.press(page.getByRole("button", { name: t("Look at {title}").replace("{title}", w.ways[0]) }));
  await expect(panel("What speaks against it")).toBeVisible();
  await expect(page.getByText(t("These are sums over assumptions, not a promise of income."))).toBeVisible();
  // A page's words are shown with the page, and the page that gave orders got nowhere.
  await expect(page.getByText("Golden Growth Course")).toHaveCount(0);
  await stop("way");

  // She doubts one. Her doubt is kept, looked into, and the sums change.
  await hands.press(button("I doubt something"));
  const ask = page.getByRole("dialog").filter({ hasText: t("What do you doubt?") });
  await hands.write(ask.getByRole("textbox"), w.doubt);
  await stop("doubt");
  await hands.press(button("Ask to look again", ask));
  await expect(said(w.changed)).toBeVisible({ timeout: 30_000 });
  // The way she doubted is still open beside the conversation, or one tap away on a phone.
  const open = panel("What speaks against it");
  if (!(await open.isVisible())) {
    await beside("Ways to earn");
    await hands.press(page.getByRole("button", { name: t("Look at {title}").replace("{title}", w.ways[0]) }));
  }
  await expect(page.getByText(t("This is less than you want to earn."))).toBeVisible();
  await hands.press(button("See what changed"));
  const changed = page.getByRole("dialog", { name: t("What changed"), exact: true });
  await expect(changed.locator("del").getByText(/^7;/)).toBeVisible();
  await stop("way-changes");
  await hands.press(button("Close", changed).first());
  await expect(changed).toBeHidden();

  // Only she chooses. The plan starts from what she chose.
  await hands.press(button("Choose this one"));
  // Making the plan is asking for it: it is written in the same conversation while she looks on.
  await hands.press(button("Make a plan of it"));
  await expect(panel("The problem")).toBeVisible();
  await expect(page.getByText(t("Ready to switch on")).last()).toBeVisible({ timeout: 30_000 });
  await stop("plan-beside");
  const [plan] = (await stage.call("plans.list", {}, ws)) as { id: string }[];
  if (!plan) throw new Error("There is no plan.");

  // The plan on its own page, and one part changed by hand.
  await page.goto(`${stage.url}/plans`);
  await expect(main.getByRole("link", { name: w.ways[0] })).toBeVisible();
  await stop("plans");
  await page.goto(`${stage.url}/plans/${plan.id}`);
  await expect(main.getByRole("heading", { name: t("The sums") })).toBeVisible();
  await stop("plan");
  await hands.press(
    page.getByRole("button", { name: t("Change: {section}").replace("{section}", t("Goals for a week")) }),
  );
  const edit = page.getByRole("dialog");
  await hands.write(edit.getByLabel(t("How many")).first(), "4");
  await stop("plan-edit");
  await hands.press(button("Save", edit));
  await expect(edit).toBeHidden();

  // What switching on starts, in full, before anything is there.
  const there = async () =>
    ((await stage.call("agents.list", {}, ws)) as { name: string }[]).map((a) => a.name);
  await hands.press(button("See what it would create"));
  const list = page.getByRole("dialog");
  await expect(list.getByRole("heading", { name: t("Starts at once") })).toBeVisible();
  await expect(list.getByRole("heading", { name: w.first })).toBeVisible();
  await expect(list.getByRole("heading", { name: w.routine })).toBeVisible();
  const yes = button("Switch it on", list);
  await expect(yes).toBeDisabled();
  expect(await there()).not.toContain(w.agent);
  await expect(yes).toBeEnabled({ timeout: 5_000 });
  await stop("switch-on");
  await hands.press(yes);
  await expect(list).toBeHidden();
  await expect(main.getByText(t("Running")).first()).toBeVisible({ timeout: 30_000 });

  // The first work was done by the plan's agent, and looked at.
  await expect(main.getByText(w.result)).toBeVisible({ timeout: 30_000 });
  expect(await there()).toContain(w.agent);
  await stop("plan-running");

  // Home carries the week from now on.
  await page.goto(stage.url);
  await expect(main.getByText(t("This week"))).toBeVisible();
  await expect(main.getByText(w.result).first()).toBeVisible();
  await stop("home-week");
  return plan.id;
}

/** Words that run past the window or out of the panel they are in, where nobody can read them. What is
 * shortened with dots on purpose is not counted, nor what can be scrolled to. */
export const pastTheEdge = (page: Page): Promise<string[]> =>
  page.evaluate(() => {
    const out: string[] = [];
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const el = n.parentElement;
      const text = n.textContent?.trim();
      if (!el || !text || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      const box = range.getBoundingClientRect();
      if (box.width < 2 || box.height < 2) continue;
      let edge = window.innerWidth;
      let cut = false;
      for (let p: Element | null = el; p && !cut; p = p.parentElement) {
        const css = getComputedStyle(p);
        if (css.textOverflow === "ellipsis" || css.clipPath !== "none" || css.webkitLineClamp !== "none")
          cut = true;
        else if (
          /auto|scroll/.test(css.overflowX) &&
          p.scrollWidth > p.clientWidth + 1 &&
          css.overflowY !== css.overflowX
        )
          cut = true;
        else if (css.overflowX !== "visible") edge = Math.min(edge, p.getBoundingClientRect().right);
      }
      if (!cut && box.right > edge + 1) out.push(text.slice(0, 80));
    }
    return out;
  });
