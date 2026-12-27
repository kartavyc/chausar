---
id: enquiry-alert
title: A new enquiry from your site
channel: email
audience: client
purpose: Passes one enquiry from a broker's site to the broker the day it arrives, sorted in code from what the visitor chose. The visitor's own words stay in Websites.
subject: "{{ tier_word }} enquiry from your site{{#if listing}} about {{ listing }}{{/if}}"
approval: always
variables: [fields, params, tier_word, listing, timeline, visit, loan, budget, name, phone, test]
---
Hello {{ fields.contact_name? }},

{{#if test}}This is a test enquiry we sent through your form to check it works; there is no buyer behind it.

{{/if}}Someone wrote through your site{{#if listing}} from the page for {{ listing }}{{/if}} and agreed to be contacted about it.

Name: {{ name }}
Phone: {{ phone }}
When they want to buy: {{ timeline }}
Site visit: {{ visit }}
Home loan: {{ loan }}
Budget: {{ budget }}

We sorted it as {{ tier_word }}: hot means they want a visit and to buy within three months, warm that they want one of the two, cold neither. Please call them yourself; we do not call buyers. Use their number only to answer this enquiry, as they agreed.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
