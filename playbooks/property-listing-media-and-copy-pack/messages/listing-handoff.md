---
id: listing-handoff
title: Private listing copy and media handoff
channel: email
audience: client
purpose: Give the authorised broker the exact property edition and designer brief.
subject: "{{ pack.key }} | Listing pack edition {{ pack.edition }}"
approval: always
variables: [pack, params]
---
Hello {{ pack.contact }},

Here is edition {{ pack.edition }} for {{ pack.key }}. {{ pack.change }} Please use the buyer copy separately from the private production and evidence notes below. Before posting, recheck the asking terms, availability, platform fields and the permissions for the actual channels. If any fact or media permission changes, pause use of this edition and tell us which item changed.

## Buyer copy

**Portal headline**
{{ pack.headline }}

**Description**
{{ pack.description }}

{{#each pack.highlights}}- {{ item.text }}
{{/each}}

{{#if pack.price_confirmed}}{{ pack.price_label }} {{ money(pack.price_minor / 100) }}{{ pack.price_period? }}, confirmed {{ pack.price_date }}.{{else}}{{ pack.price_note }}{{/if}}
{{ pack.availability_note }}
Contact the listing agent to confirm terms and arrange a viewing.

**Share-card copy**
{{ pack.card }}
{{#if pack.price_confirmed}}{{ pack.price_label }} {{ money(pack.price_minor / 100) }}{{ pack.price_period? }} as of {{ pack.price_date }}.{{else}}{{ pack.price_note }}{{/if}} {{ pack.availability_note }}

## Private production brief

**Portal photo order and captions**
{{#each pack.photos}}- {{ item.file }} — {{ item.caption }}. Alt text: {{ item.alt }}.
{{/each}}

**One-page brochure**
Use the first cleared photo above and the portal headline. Put the highlights and the dated terms above the viewing invitation. Use the remaining cleared photos only if they fit at readable size. Verify the broker's public contact route before adding it.

**Four-page brochure**
Page 1 uses the cover photo and headline. Page 2 groups the interior photos with the highlights. Page 3 uses the plan instructions below or the remaining cleared photos. Page 4 carries the dated terms and viewing invitation. Use the cleared filenames above and keep the edition number in your production files.

**Floor-plan instructions**
{{ pack.plan_note }}
{{#each pack.rooms}}- {{ item.label }}: {{ item.length }} × {{ item.width }} {{ item.unit }}.
{{/each}}

For the share card, keep the cover image, short copy and date legible on a phone. The photo list names the cleared files your designer should use. Your team supplies the files, makes the exports and checks final crops, dimension labels and current channel requirements. Keep the private notes out of the finished artwork.

## Private source index

Source snapshot: {{ pack.snapshot }}.
{{#each pack.facts}}- {{ item.label }} — {{ item.source }}.
{{/each}}
{{#each pack.photos}}- {{ item.file }} — rights reference {{ item.grant }}, approved derivative {{ item.revision }}.
{{/each}}

Please reply with edition {{ pack.edition }} and either your acceptance or one consolidated list of corrections. If you plan to change any wording or swap a file before publication, identify the new evidence for that item.

Regards,
{{ params.desk_name }}
