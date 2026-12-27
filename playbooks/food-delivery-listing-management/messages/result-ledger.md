---
id: result-ledger
title: Storefront correction result
channel: document
audience: client
purpose: Give the restaurant a record for the particular storefront item checked.
subject: "{{ fields.item_name }} | {{ storefront.locality }} | listing result"
approval: always
variables: [fields, storefront, state]
---
# Storefront correction result

| Listing detail | Value |
| --- | --- |
| Outlet | {{ storefront.locality }} |
| Listing | {{#if storefront.platform == 'swiggy'}}Swiggy{{else}}Zomato{{/if}} / {{ storefront.storefront_ref }} |
| Dish and variant | {{ fields.item_name }} / {{ fields.sku }} |
| Authorized menu revision | {{ fields.source_ref }} |
| Before capture | {{ fields.before_ref }} |
| Platform reference | {{ fields.result_ref }} |

{{#if state == 'verified'}}## Matched the approved row on {{ date(fields.observed_on) }}

The customer-view capture {{ fields.after_ref }} shows these values for this item.

| Observed detail | Value |
| --- | --- |
| Customer-displayed item price | {{ money(fields.observed_price) }} |
| Tax display | {{#if fields.observed_tax == 'included'}}Included in the item price{{else}}{{#if fields.observed_tax == 'added_in_checkout'}}Added at checkout{{else}}No tax displayed{{/if}}{{/if}} |
| Kitchen disclosure | {{ fields.observed_allergens }} |
| Availability | {{ fields.observed_availability }} |

We also checked the item and variant, category and wording in that capture. Your earlier capture and platform reference show where this correction started and how it was submitted.
{{else}}## Open item

{{#if fields.result_status == 'pending'}}The merchant submitted this row. We are waiting for customer-view evidence.{{else}}{{#if fields.result_status == 'rejected'}}The platform rejected this submission.{{else}}The customer view differs from the approved correction.{{/if}}{{/if}}

{{ fields.result_note }}

{{#if fields.after_ref}}The customer-view capture {{ fields.after_ref }} on {{ date(fields.observed_on) }} shows these values.

| Field | Approved | Observed |
| --- | --- | --- |
| Customer-displayed item price | {{ money(fields.menu_price) }} | {{ money(fields.observed_price) }} |
| Tax display | {{ fields.tax_mode }} | {{ fields.observed_tax }} |
| Kitchen disclosure | {{ fields.allergen_text }} | {{ fields.observed_allergens }} |
| Availability | {{ fields.availability }} | {{ fields.observed_availability }} |

{{/if}}The owner can use the platform reference to check the outstanding submission. Any correction based on new facts needs a new review.
{{/if}}
The stock decision on your change packet has a review date of {{ date(fields.review_on) }}. Please confirm current availability with this outlet on that date and let the desk know if the kitchen's stock or recipe changes earlier.
