# Writing a dashboard report page

Start with what the owner needs to decide. Give the figures, the time period and where the numbers came from. Put the next step close to the result it follows from. The [example shop report](../crates/dashboards/tests/shop-week.html) uses fictional figures and adapts to a narrow phone.

## Start with your records

In **Dashboards → Reports and briefings**, choose **Business figures**, **Plan my day**, **Meeting briefing**, **Status update** or **Deep research**. Choose **Write on a dashboard** and pick a saved dashboard. You can also open a dashboard and choose **Add report**. If you have no dashboards yet, make one from a template first.

- Open a Money amount to check its records. **Insert these figures in the report** copies the period, amounts, currencies and source counts. The outstanding balance covers all open invoices. A missing amount stays missing.
- For other reports, choose the appointments, promises, tasks or saved evidence to include. Check the exact text of each line. A title can contain private details. The date on a source may be when it was updated or captured.
- Check all-day events by date. For example, a shop closure from Monday through Wednesday covers all three days. If a calendar entry moves or a research source changes before saving, review the updated details or remove the source. Your previous report stays in place.
- Open **Fill in the sections**. Add findings next to their sources and give the period and unit for each figure. Put estimates and their basis in the estimates field. Unanswered questions appear under **Still to check** once you add content.
- Review the text, choose **Preview report**, then **Save report**. Everyone with access to the dashboard can read it. The page is a dated copy. To revise it, reopen the page and choose **Edit report**. Editing the Markdown directly keeps the text and ends the guided steps.

Writing on a dashboard uses no model. **Open as draft** is a separate option for chat. It copies your request and context, leaves records behind and waits for you to review the message. Opening a starter never searches the web, reads your mail or sends a message.

## Prepare a report with an assistant

With a saved dashboard, choose a starter and enter any details it asks for. Choose **Prepare with AI** to review the assistant, request and available tools. You can choose an installed agent such as Weekly reporter. Only **Ask in chat** starts the AI request, which may cost money. Its read tools can return other matching workspace records beyond the examples on screen.

In the finished chat, choose **Review report** and a dashboard. Business figures uses this month’s invoiced sales before tax, receipts, refunds and expenses, plus the current balance across all open invoices. Other starters show up to five matching records the assistant retrieved. Day planning covers booked appointments and due promises and tasks. Meeting preparation uses booked appointments through the next seven days. Status uses tasks. Research uses saved evidence. This request has no web, calendar sync, email, sending or dashboard writing tools.

Remove any private lines and add your own notes under **Fill in the sections**. The assistant’s advice stays in chat. Preview and save both check the original sources. If a record changes or the workspace day ends, make a fresh request. When the assistant found no usable records, check the date and details or write the report yourself. To return after restarting, select the same starter and choose **Reopen today’s report chat**. This finds the latest matching request among the last 30 completed runs and does not ask the AI again. Unsaved edits are local to the open editor.

## Preview and save with operations

Use `dashboards.report_preview` with `format` set to `html` or `markdown` and the whole page as `body`. Preview uses the same checks as saving. Fix any error and preview again. A rejected edit leaves the saved version unchanged. Read the latest dashboard with `dashboards.get`, then call `dashboards.report_save` with the same body, format, dashboard id, version and a title. Include the report’s page id in `page` to update that tab. Only its original agent or the owner can change it. Saving an identical report keeps the same version.

## What fits on a page

- Keep the source within 64 KiB, 4,096 parsed nodes and 32 levels of nesting. Split longer reports across tabs.
- Markdown accepts headings, paragraphs, lists, numbered steps, checklists, block quotes, code, footnotes and tables with column alignment. Check marks are text. Use HTML for the whole page if you need a custom layout.
- HTML accepts a complete document or a body fragment. Use headings, sections, figures, captions, lists, tables and text. Put a heading in the body even when the document has a title. The tab uses the title from the save request.
- Use table headers with `scope`, and cell spans up to 64. Search and sort work on rectangular tables with a single row of column headings. Merged cells and nested tables stay in reading order.
- Use an inline SVG with a numeric `viewBox` for a chart. Use `g`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon` and `text` with numeric coordinates and simple fill and stroke colours. Give the chart an `aria-label` or `title` for a text alternative. Include the figures in a caption or table alongside it.

## Styling HTML

Put a style sheet in the document head. Use element names, classes, IDs, descendant selectors and simple child selectors. Use width or colour scheme media queries for responsive layouts. Supported settings include text size and weight, font families available on the device, alignment, line height, hex and RGB colours, colour variables, borders, margins, padding, grid columns, flex layout and gaps. For example, `grid-template-columns: repeat(3, minmax(0, 1fr))` makes three equal columns. Switch to `1fr` on narrow screens.

A rejected style rule is numbered from one within its style sheet. Simplify the rule and try again. Unsupported inline declarations and event attributes are discarded so older reports remain readable. Review the preview before saving.

The viewer rebuilds the report in a sandbox without network or script access. Leave out links, images, imports, forms, embedded pages and scripts. Author styles stay inside the frame. Downloads and snapshots use the dashboard’s own styles. The print view uses chart descriptions and table text.
