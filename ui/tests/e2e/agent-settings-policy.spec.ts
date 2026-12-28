import type { Agent, Conversation, Me, Policy } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { pairMember } from "./pair-member";

// A client key is shown once. Keep it out of browser recordings and failure captures.
test.use({ trace: "off", screenshot: "off", video: "off" });

const labels = {
  en: {
    scripts: "Local scripts",
    mcp: "MCP client keys",
    issue: "Create MCP key",
    keyName: "Key name",
    member: "Member device",
    create: "Create key",
    created: "MCP client key created",
    done: "Done",
    revoke: "Revoke key",
    revoked: "Key revoked",
    shared: "Manage this shared key in workspace settings.",
    mail: "Email sending",
    allow: "Allow email without asking",
    service: "Email service",
    address: "Recipient address",
    review: "Review email permission",
    reviewFor: "Review email permission for Print reviewer",
    save: "Save email permission",
    cancel: "Cancel",
    remove: "Remove email permission",
    removeFor: "Remove email permission for Print reviewer?",
    requireReview: "Require review for inbox email",
    reviewRequired: "This agent’s email rule requires approval for every inbox email.",
    quiet: "Inbox quiet hours are 22:00 to 06:00 in the workspace time zone.",
  },
  hi: {
    scripts: "इस कंप्यूटर की स्क्रिप्ट",
    mcp: "MCP क्लाइंट की कुंजियाँ",
    issue: "MCP कुंजी बनाएँ",
    keyName: "कुंजी का नाम",
    member: "सदस्य का डिवाइस",
    create: "कुंजी बनाएँ",
    created: "MCP क्लाइंट की कुंजी बन गई",
    done: "हो गया",
    revoke: "कुंजी रद्द करें",
    revoked: "कुंजी रद्द की गई",
    shared: "इस साझा कुंजी का प्रबंधन कार्यक्षेत्र की सेटिंग में करें।",
    mail: "ईमेल भेजना",
    allow: "बिना पूछे ईमेल भेजने दें",
    service: "ईमेल सेवा",
    address: "पाने वाले का ईमेल पता",
    review: "ईमेल की अनुमति देखें",
    reviewFor: "Print reviewer की ईमेल अनुमति की समीक्षा करें",
    save: "ईमेल की अनुमति सहेजें",
    cancel: "रद्द करें",
    remove: "ईमेल की अनुमति हटाएँ",
    removeFor: "Print reviewer की ईमेल अनुमति हटाएँ?",
    requireReview: "इनबॉक्स से ईमेल भेजने से पहले मंज़ूरी माँगें",
    reviewRequired: "इस एजेंट के नियम के अनुसार इनबॉक्स से भेजे जाने वाले हर ईमेल के लिए मंज़ूरी ज़रूरी है।",
    quiet: "कार्यक्षेत्र के समय क्षेत्र में इनबॉक्स का शांत समय 22:00 से 06:00 तक है।",
  },
} as const;

for (const language of ["en", "hi"] as const) {
  test(`desktop agent settings issue and revoke only scoped script and email permissions (${language})`, async ({
    clientApiApp: app,
    page,
  }) => {
    test.setTimeout(60_000);
    const words = labels[language];
    await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
    const ws = await app.workspace("Fictional print studio");
    const createAgent = (name: string) =>
      app.call("agents.create", { name, autonomy: "prepare" }, ws) as Promise<Agent>;
    const agent = await createAgent("Print reviewer");
    const peer = await createAgent("Print archivist");
    const member = await pairMember(app, ws);
    const { device_id } = (await member.call("people.me", {}, ws)) as Me;
    const listRules = () => app.call("permissions.list", {}, ws) as Promise<Policy[]>;
    const listKeys = async () =>
      (await app.call("devices.client_key_settings", {}, ws)) as {
        mcp: { keys: { name: string; bot_ids: string[]; revoked_at?: number | null }[] };
      };
    const key = async (name: string) => (await listKeys()).mcp.keys.find((row) => row.name === name);
    await app.call(
      "devices.mcp_key_issue",
      { name: "Shared print integration", device_id, workspace_id: ws, bot_ids: [agent.id, peer.id] },
      ws,
    );
    await app.call(
      "devices.mcp_key_issue",
      { name: "Archive integration", device_id, workspace_id: ws, bot_ids: [peer.id] },
      ws,
    );
    await app.call("inbox.settings_save", { quiet_from: 22, quiet_to: 6, active_minutes: 45 }, ws);
    await app.call(
      "permissions.save",
      { policy: { title: "Keep workspace review", rule: "ask", scope: { tools: ["inbox.send"] } } },
      ws,
    );
    await app.call(
      "permissions.save",
      {
        policy: {
          title: "Keep archive review",
          rule: "deny",
          scope: { tools: ["inbox.send"], agent_ids: [peer.id] },
        },
      },
      ws,
    );
    const originalRules = await listRules();

    await page.addInitScript(
      ({ url, token, language }) => {
        Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
        localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
      },
      { url: app.url, token: app.token, language },
    );
    await page.setViewportSize({ width: language === "hi" ? 390 : 1440, height: 844 });
    const agentPath = `/agents/${agent.id}?tab=preferences`;
    if (language === "en") {
      const chat = (await app.call(
        "conversations.create",
        { kind: "direct", agent_ids: [agent.id] },
        ws,
      )) as Conversation;
      await app.open(page, `/chat/${chat.id}`, ws);
      await page.getByRole("main").getByRole("button", { name: "More for this conversation" }).click();
      await page.getByRole("menuitem", { name: "Agent settings", exact: true }).click();
      await page
        .getByRole("radiogroup", { name: "Show", exact: true })
        .getByRole("radio", { name: "Preferences", exact: true })
        .click();
    } else {
      await app.open(page, agentPath, ws);
    }

    const scripts = page.getByRole("region", { name: words.scripts, exact: true });
    const mcp = scripts.getByRole("region", { name: words.mcp, exact: true });
    const issued = mcp.getByRole("listitem").filter({ hasText: "Print-only integration" });
    const shared = mcp.getByRole("listitem").filter({ hasText: "Shared print integration" });
    await expect(shared.getByText(words.shared, { exact: true })).toBeVisible();
    await expect(shared.getByRole("button", { name: words.revoke, exact: true })).toHaveCount(0);
    await expect(mcp.getByText("Archive integration", { exact: true })).toHaveCount(0);
    await mcp.getByRole("button", { name: words.issue, exact: true }).click();
    const issue = page.getByRole("dialog", { name: words.issue, exact: true });
    const issueButton = issue.getByRole("button", { name: words.create, exact: true });
    await issue.getByRole("textbox", { name: words.keyName, exact: true }).fill("Print-only integration");
    await expect(issueButton).toBeDisabled();
    await issue.getByRole("combobox", { name: words.member, exact: true }).click();
    await page.getByRole("option", { name: "Fictional member's desktop", exact: true }).click();
    await expect(issue.getByText(/Print reviewer/)).toBeVisible();
    await expect(issue.getByText(/Print archivist/)).toHaveCount(0);
    await issueButton.click();
    await page
      .getByRole("dialog", { name: words.created, exact: true })
      .getByRole("button", { name: words.done, exact: true })
      .click();
    await expect.poll(() => key("Print-only integration")).toMatchObject({ bot_ids: [agent.id] });

    const mail = page.getByRole("region", { name: words.mail, exact: true });
    await expect(mail.getByText(words.quiet, { exact: true })).toBeVisible();
    await expect(mail.getByText("Keep workspace review", { exact: true })).toBeVisible();
    await expect(mail.getByText("Keep archive review", { exact: true })).toHaveCount(0);
    await mail.getByRole("button", { name: words.allow, exact: true }).click();
    const draft = page.getByRole("dialog", { name: words.allow, exact: true });
    await draft.getByRole("combobox", { name: words.service, exact: true }).click();
    await page.getByRole("option", { name: "Gmail", exact: true }).click();
    const address = draft.getByRole("textbox", { name: words.address, exact: true });
    const reviewButton = draft.getByRole("button", { name: words.review, exact: true });
    await address.fill("@example.test");
    await expect(reviewButton).toBeDisabled();
    await address.fill("print+proof@example.test");
    await reviewButton.click();
    const review = page.getByRole("dialog", { name: words.reviewFor, exact: true });
    await expect(review.getByText("print+proof@example.test", { exact: true })).toBeVisible();
    await expect(review.getByText("Print reviewer", { exact: true })).toBeVisible();
    expect(await listRules()).toEqual(originalRules);
    await review.getByRole("button", { name: words.save, exact: true }).click();
    await expect.poll(listRules).toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          origin: "owner:agent-email",
          scope: expect.objectContaining({
            agent_ids: [agent.id],
            tools: ["inbox.send"],
            effects: ["send"],
            connectors: ["gmail"],
            recipients: ["print+proof@example.test"],
          }),
        }),
      ]),
    );

    await page.goto(app.url + `/agents/${peer.id}?tab=preferences`);
    await expect(mail.getByText("Keep archive review", { exact: true })).toBeVisible();
    await expect(mail.getByText("print+proof@example.test", { exact: true })).toHaveCount(0);
    await expect(mcp.getByText("Archive integration", { exact: true })).toBeVisible();
    await expect(mcp.getByText("Print-only integration", { exact: true })).toHaveCount(0);
    await page.goto(app.url + agentPath);
    await mail.getByRole("button", { name: words.remove, exact: true }).click();
    const remove = page.getByRole("dialog", { name: words.removeFor, exact: true });
    await remove.getByRole("button", { name: words.cancel, exact: true }).click();
    expect(await listRules()).toHaveLength(originalRules.length + 1);
    await mail.getByRole("button", { name: words.remove, exact: true }).click();
    await remove.getByRole("button", { name: words.remove, exact: true }).click();
    await expect.poll(listRules).toEqual(originalRules);
    await mail.getByRole("button", { name: words.requireReview, exact: true }).click();
    await review.getByRole("button", { name: words.save, exact: true }).click();
    await expect(mail.getByText(words.reviewRequired, { exact: true })).toBeVisible();
    const savedReviewRule = async () => (await listRules()).find((p) => p.origin === "owner:agent-email");
    await expect
      .poll(savedReviewRule)
      .toMatchObject({ rule: "ask", scope: { agent_ids: [agent.id], recipients: [] } });
    await issued.getByRole("button", { name: words.revoke, exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: words.revoke, exact: true }).click();
    await expect(issued.getByText(words.revoked, { exact: false })).toBeVisible();
    await expect
      .poll(async () => (await key("Print-only integration"))?.revoked_at)
      .toEqual(expect.any(Number));
    expect((await key("Shared print integration"))?.revoked_at).toBeNull();
    expect((await key("Archive integration"))?.revoked_at).toBeNull();
  });
}
