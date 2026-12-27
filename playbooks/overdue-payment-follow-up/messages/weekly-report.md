---
id: weekly-report
title: Weekly report to a client
channel: email
audience: client
purpose: One page each week, worked out in code from the client's own records, covering everything recorded since the last report.
subject: "Your overdue invoices: report to {{ date(today) }}"
approval: always
variables: [fields, params, metrics, listed, report, invoices, today]
---
Hello {{ fields.contact_name? }},

{{#if report.first}}This is your first report. It covers everything we have recorded since you started with us, up to {{ date(report.to) }}.{{else}}This report covers everything we recorded from your last report on {{ date(report.last_on) }} up to {{ date(report.to) }}, whatever day the money arrived.{{/if}}

{{#if coalesce(metrics.payments_in_period, 0) == 0}}No payments were recorded in that time.
{{else}}Payments recorded: {{ money(coalesce(metrics.paid_in_period, 0)) }} in {{ metrics.payments_in_period }} {{#if metrics.payments_in_period == 1}}payment{{else}}payments{{/if}}, of which {{ money(coalesce(metrics.collected_after_reminders, 0)) }} came after one of our reminders.

{{#each listed.paid_in_period}}- {{ money(item.fields.amount) }} from {{ item.invoice.debtor_name }} for {{ item.invoice.number }}, paid on {{ date(item.fields.received_on) }}.
{{/each}}{{/if}}
Still owed: {{ money(sum(invoices, 'fields.outstanding')) }} on {{ len(invoices) }} {{#if len(invoices) == 1}}invoice{{else}}invoices{{/if}}.

{{#each invoices}}- {{ item.fields.number }}, {{ item.fields.debtor_name }}: {{ money(item.fields.outstanding) }}, {{ item.fields.days_overdue }} days past due. {{#if item.state == 'reminding'}}Reminders running, {{ coalesce(item.fields.ladder_step, 0) }} sent.{{/if}}{{#if item.state == 'promised'}}Promised for {{ date(item.fields.promise_date) }}.{{/if}}{{#if item.state == 'disputed'}}Disputed; waiting for your decision.{{/if}}{{#if item.state == 'decision'}}All reminders sent; waiting for your decision.{{/if}}{{#if item.state == 'escalated'}}With your adviser.{{/if}}{{#if item.state == 'open'}}Not reminded: {{#if not item.fields.debtor_is_business}}the customer is an individual{{else}}{{#if not item.fields.delivery_proof}}no delivery proof on file{{else}}{{#if empty(item.fields.debtor_email)}}no contact email{{else}}you have not confirmed the contact{{/if}}{{/if}}{{/if}}.{{/if}}
{{/each}}
If a customer has paid you and it is not shown here, please tell us the date, amount and reference, and we will record it before the next reminder.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
