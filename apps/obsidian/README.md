# Chausar Chat for desktop Obsidian

With the UI dependencies installed, run `apps/obsidian/package.sh` in the repository. Copy the generated `dist/obsidian/chausar-chat` folder into the vault's `.obsidian/plugins/` folder. In Obsidian 1.11.4 or later, enable Chausar Chat under Community plugins.

1. Start Chausar on the same computer or use your own trusted HTTPS host. Pair a device as a member for the business you want. Choose only that business.
2. In Obsidian's command palette, run **Chausar Chat → Open chat**. Check the local port and enter the one-time pairing code. The default port is 4680.
3. Choose a business and agent. Use **Ask about selected text** for a passage or **Ask about this note** for a whole note. Review the text and ask a question. Only **Send** shares the text with that chat and the configured AI. For confidential notes, remove sensitive passages first.

Each business and agent has a separate conversation. The window displays recent text replies. New chat leaves the previous conversation in Chausar. To revoke access, remove the device in Chausar and disconnect in the plugin.

For remote use enter the HTTPS origin of the Chausar server or its trusted reverse proxy. Verify the destination on the pairing prompt. That endpoint must serve the Chausar API at the root. It sees the pairing code, device credentials and selected content. Redirects are refused. There is no third-party account relay. The plugin keeps the destination and paired token in Obsidian's [secret storage](https://github.com/obsidianmd/obsidian-api/blob/master/obsidian.d.ts) and saves the secret name and chat identifiers in plugin settings. The plugin never indexes the vault. Pairing grants the permissions of the selected device role. A paired device can do more than the three commands exposed by this plugin.

The end-to-end test in `ui/tests/e2e/obsidian.spec.ts` exercises the client with an isolated Chausar engine and simulated AI, including device revocation. A separate check inside Obsidian is needed for the desktop window.
