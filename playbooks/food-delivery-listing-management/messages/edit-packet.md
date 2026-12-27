---
id: edit-packet
title: Proposed menu correction
channel: document
audience: client
purpose: Show the exact row the manager is being asked to approve.
subject: "{{ fields.item_name }} | {{ storefront.locality }} | correction for approval"
approval: always
variables: [fields, storefront]
---
# Menu correction for your review

| Listing detail | Value |
| --- | --- |
| Outlet | {{ storefront.locality }} |
| Partner storefront | {{#if storefront.platform == 'swiggy'}}Swiggy{{else}}Zomato{{/if}} / {{ storefront.storefront_ref }} |
| Item | {{ fields.item_name }} / {{ fields.sku }} |
| Menu revision | {{ fields.source_ref }} |
| Before capture | {{ fields.before_ref }} |

## What was on the listing

{{ fields.prior_listing }}

## What the editor should enter after approval

| Field | Proposed value |
| --- | --- |
| Category | {{ fields.category_name }} |
| Description | {{ fields.description_text }} |
| Customer-displayed item price | {{ money(fields.menu_price) }} |
| Tax display | {{#if fields.tax_mode == 'included'}}Included in the item price{{else}}{{#if fields.tax_mode == 'added_in_checkout'}}Added at checkout{{else}}No tax displayed{{/if}}{{/if}} |
| Kitchen disclosure to use as written | {{ fields.allergen_text }} |
| Availability | {{ fields.availability }} |
| Stock decision and effective time reference | {{ fields.stock_ref }} |

Check availability again on {{ date(fields.review_on) }} in the outlet's local time.

Please confirm the storefront, exact values and effective time. If a value has changed since the menu revision was issued, return the row for another review. After approval, your portal editor can apply this row and return the platform reference and a dated customer-view capture.
