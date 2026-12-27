---
name: quote-from-brief
description: Turn a customer's brief into a draft offer. Use when a lead or customer has described work they want and the owner asks for a quote.
---

# Quote from a brief

## Read the brief

1. List each piece of work the brief asks for, in the customer's own words.
2. Match each piece to one of the business's services. Read the services with objects.query on
   type service. Use the service's own name, unit and price.
3. Anything that matches no service goes on a separate list for the owner. Do not price it.

## Draft the offer

- One line per matched piece of work: the service, the quantity, its unit price from the service.
- Let Chausar work out totals and tax with money.price. Never add up yourself.
- Save it as a draft offer with money.offer_save, linked to the customer or lead.
- Write a two-line cover note that repeats what the customer asked for and when they need it.

## Hand it over

Tell the owner: the offer number, its total as Chausar worked it out, and the list of anything
you could not price. The owner sends it, not you.
