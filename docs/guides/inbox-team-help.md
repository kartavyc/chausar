# Ask your team about a customer message

Use a business workspace with a member who can read and answer in the main team chat. The owner on the host chooses what moves in each direction.

1. In the main team chat, open **Link messaging apps**. Choose the approved sender, account and chat along with the public business facts the agent may use. Linking alone shares no messages. A new message must arrive after the link is saved.
2. Open that conversation in **Inbox** and choose **Ask the team**. Check the service, account, sender, chat, full text and everyone who can read it. Choose a chat if more than one is linked. **Post to team** opens the selected chat. Its readers see the service, chat, sender and message. People who gain access later may also see the post.
3. In the chat, choose **Team post**, then reply directly to the customer post. Write only words suitable for the customer. The post and the answer stay out of agent history. Neither starts an agent turn.
4. On the answer, the owner chooses **Prepare customer reply**. Check the original account, chat, sender and exact reply. A reply in a shared channel is visible to the group. **Save draft in Inbox** returns to the original conversation. Only the selected words go into the draft.
5. Open **Review draft** on **Reply from the team**. This is a separate decision. The usual Inbox sending, account, contact and delivery checks still apply. One member asking a question does not give permission to contact the whole group. If Inbox blocks the reply, leave it unsent. During quiet hours, come back to review it later. Discard an unwanted draft.

Slack conversations and threads, scoped Discord conversations and approved Telegram groups are eligible. A Telegram topic cannot be targeted by the current Inbox sender. Reply in the topic in Telegram. Files, incomplete messages, earlier arrivals, imported messages and replies to unrelated posts are excluded. The team may need to write a new text-only answer. If the sender, link, account, latest message, answer or team access changes, check the originals again. Removing a link blocks future use. It leaves existing team posts in the chat.

## Operations

| Operation | Input | Result |
| --- | --- | --- |
| `inbox.team_help_preview` | Inbox thread `id` | Latest eligible arrival, original route details, exact post and linked rooms with readers and revisions |
| `inbox.ask_team` | Same thread `id` and selected room `revision` | Team chat `id` |
| `inbox.team_reply_preview` | Direct team answer `id` | Original post and destination, selected text and review revision |
| `inbox.team_reply` | Same answer `id` and `revision` | Original Inbox thread `id` |

All four operations are local to the host owner. The post uses the existing team message and its review marker. The draft uses the Inbox outbox key for the arrival. Retrying the same review after a restart returns the existing result. A different room or answer cannot replace it. No new table, grant, schedule or automatic delivery is created.
