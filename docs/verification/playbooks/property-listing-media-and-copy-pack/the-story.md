# Larkfield from quote to accepted edition

The fictional broker received the quote and intake note, a dated rental edition, and a replacement with unconfirmed terms. The acceptance was tied to edition 2. The billing routine produced one draft.

Scenario `larkfield` passed 52 steps. The local checker supplied the model answers, review choices and approvals. All entries below went to stand-in mailboxes.

## 1. A listing pack for Dune Property Office

- Story time `2026-12-16 15:40`
- Stand-in sender `con_listing_desk`
- Stand-in recipient `dune@dune-office.example`
- Record `lp_broker Dune Property Office`
- Purpose `sales`
- Prepared in step 3: the workflow find-invited-brokers ran
- Released in step 4: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dune Vale,
>
> I’m following up on your introduction through Slate Studio about the apartment pack for your next turnover. Paper Lantern Listing Desk prepares the English listing copy, photo order and brochure brief from the facts and images your office has cleared.
>
> If you would like to try one listing, tell me which portal and brochure formats matter and who checks the property facts. I can send the scope and price before you share any material.
>
> Regards,
> Paper Lantern Listing Desk
>
> If you would prefer no further notes, reply stop.

## 2. One residential listing pack for Garnet Property Office

- Story time `2026-12-16 15:50`
- Stand-in sender `con_listing_desk`
- Stand-in recipient `garnet@garnet-office.example`
- Record `lp_broker Garnet Property Office`
- Purpose `service`
- Prepared in step 9: the workflow send-listing-offer ran
- Released in step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Garnet Vale,
>
> For one residential resale or rental, we can prepare English portal and share-card copy, an ordered set of references and captions for your cleared photos, and briefs for one-page and four-page brochures. When you have a cleared, dimensioned source plan, we also include a redraw brief for an illustrative plan. The private fact sheet shows where the details came from.
>
> The service fee for one accepted listing is ₹4,200. No GST is added. One consolidated correction is included before acceptance. Payment is due 14 days after invoice issue.
>
> This scope covers the words and production brief. Your team handles final exports, proofing and portal posting. Once you confirm who will approve the pack and where it will be used, we can agree a review date based on the files and clearances available.
>
> Regards,
> Paper Lantern Listing Desk

## 3. What we need for your listing pack

- Story time `2026-12-17 15:50`
- Stand-in sender `con_listing_desk`
- Stand-in recipient `garnet@garnet-office.example`
- Record `lp_broker Garnet Property Office`
- Purpose `service`
- Prepared in step 13: the workflow request-listing-evidence ran
- Released in step 14: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Garnet Vale,
>
> Please confirm these details for the first property.
>
> - The stable listing reference and who has written authority to market the property and approve this pack.
> - The locality you want buyers to see, property type, floor or room count you want stated, and the document and page supporting each figure. Please identify whether the area is carpet or another stated basis.
> - The asking amount, sale or monthly rent, and availability, each with a confirmation date. Tell us if either figure or status should be omitted or still needs checking.
> - The redacted photos you want to reuse, who granted permission, and where we can use each one. If you need a plan brief, include the cleared plan revision and its labelled dimensions and units.
> - The intended channels and your review of any local advertising requirements. Flag any project registration, required disclosure or disputed measurement first.
>
> Agree a private transfer route with us for redacted excerpts and cleared derivatives. Please keep signatures, identity documents, tenant details, exact private addresses, access codes and geotags out of the material you supply for the pack.
>
> Regards,
> Paper Lantern Listing Desk

## 4. LF-07 | Listing pack edition 1

- Story time `2026-12-18 15:50`
- Stand-in sender `con_listing_desk`
- Stand-in recipient `garnet@garnet-office.example`
- Record `lp_edition LF07-E1`
- Purpose `delivery`
- Prepared in step 17: the workflow prepare-listing-pack ran
- Released in step 21: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Garnet Vale,
>
> Here is edition 1 for LF-07. This is the first pack for this listing. Please use the buyer copy separately from the private production and evidence notes below. Before posting, recheck the asking terms, availability, platform fields and the permissions for the actual channels. If any fact or media permission changes, pause use of this edition and tell us which item changed.
>
> ## Buyer copy
>
> **Portal headline**
> 2-bedroom apartment for rent in Larkfield
>
> **Description**
> This 2-bedroom apartment in Larkfield is offered for rent. The documented carpet area is 742 sq ft. Features include a balcony and a separate kitchen.
>
> - 742 sq ft carpet area
> - 2 bedrooms
> - Balcony
> - Separate kitchen
>
>
> Asking rent: ₹34,500 per month, confirmed 2026-12-16.
> Availability was confirmed on 2026-12-16.
> Contact the listing agent to confirm terms and arrange a viewing.
>
> **Share-card copy**
> Apartment for rent in Larkfield · 2 bedrooms · 742 sq ft carpet area
> Asking rent: ₹34,500 per month as of 2026-12-16. Availability was confirmed on 2026-12-16.
>
> ## Private production brief
>
> **Portal photo order and captions**
> - lark-living-v2.jpg — Living room. Alt text: Living area of the property.
> - lark-kitchen-v1.jpg — Kitchen. Alt text: Kitchen in the property.
> - lark-balcony-v2.jpg — Balcony. Alt text: Balcony at the property.
>
>
> **One-page brochure**
> Use the first cleared photo above and the portal headline. Put the highlights and the dated terms above the viewing invitation. Use the remaining cleared photos only if they fit at readable size. Verify the broker's public contact route before adding it.
>
> **Four-page brochure**
> Page 1 uses the cover photo and headline. Page 2 groups the interior photos with the highlights. Page 3 uses the plan instructions below or the remaining cleared photos. Page 4 carries the dated terms and viewing invitation. Use the cleared filenames above and keep the edition number in your production files.
>
> **Floor-plan instructions**
> Use only the recorded source layout and the dimensions below. Preserve orientation and units. Label the illustration “Not to scale. For illustration only.”
> - Living room (L): 4.20 × 3.50 m.
> - Kitchen (K): 3.20 × 2.70 m.
> - Bedroom (B1): 3.60 × 3.30 m.
>
>
> For the share card, keep the cover image, short copy and date legible on a phone. The photo list names the cleared files your designer should use. Your team supplies the files, makes the exports and checks final crops, dimension labels and current channel requirements. Keep the private notes out of the finished artwork.
>
> ## Private source index
>
> Source snapshot: LF07-E1.
> - Transaction — MKT-04 row 1.
> - Property type — LAY-02 p 1.
> - Public locality — MKT-04 row 2.
> - 742 sq ft carpet area — AR-03 p 2 row 4.
> - 2 bedrooms — LAY-02 p 1 rooms.
> - Balcony — LAY-02 p 1 B.
> - Separate kitchen — LAY-02 p 1 K.
> - Plan source and rights — LAY-02 p 1 / layout-v2 / PLAN-ACK-07.
> - Plan Living room (L) dimensions — LAY-02 p 1 L.
> - Plan Kitchen (K) dimensions — LAY-02 p 1 K.
> - Plan Bedroom (B1) dimensions — LAY-02 p 1 B1.
> - Dated asking amount — ASK-07 row 1.
> - Dated availability — ASK-07 row 2.
>
> - lark-living-v2.jpg — rights reference IMG-ACK-11, approved derivative photo-v2.
> - lark-kitchen-v1.jpg — rights reference IMG-ACK-12, approved derivative photo-v1.
> - lark-balcony-v2.jpg — rights reference IMG-ACK-13, approved derivative photo-v2.
>
>
> Please reply with edition 1 and either your acceptance or one consolidated list of corrections. If you plan to change any wording or swap a file before publication, identify the new evidence for that item.
>
> Regards,
> Paper Lantern Listing Desk

## 5. LF-07 | Listing pack edition 2

- Story time `2026-12-19 15:50`
- Stand-in sender `con_listing_desk`
- Stand-in recipient `garnet@garnet-office.example`
- Record `lp_edition LF07-E2`
- Purpose `delivery`
- Prepared in step 36: the workflow prepare-listing-pack ran
- Released in step 37: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Garnet Vale,
>
> Here is edition 2 for LF-07. This replaces edition 1. The review covered asking terms or availability and the production brief. Please use the buyer copy separately from the private production and evidence notes below. Before posting, recheck the asking terms, availability, platform fields and the permissions for the actual channels. If any fact or media permission changes, pause use of this edition and tell us which item changed.
>
> ## Buyer copy
>
> **Portal headline**
> 2-bedroom apartment for rent in Larkfield
>
> **Description**
> This 2-bedroom apartment in Larkfield is offered for rent. The documented carpet area is 742 sq ft. Features include a balcony and a separate kitchen.
>
> - 742 sq ft carpet area
> - 2 bedrooms
> - Balcony
> - Separate kitchen
>
>
> Asking terms are awaiting confirmation.
> Availability is awaiting confirmation.
> Contact the listing agent to confirm terms and arrange a viewing.
>
> **Share-card copy**
> Apartment for rent in Larkfield · 2 bedrooms · 742 sq ft carpet area
> Asking terms are awaiting confirmation. Availability is awaiting confirmation.
>
> ## Private production brief
>
> **Portal photo order and captions**
> - lark-living-v2.jpg — Living room. Alt text: Living area of the property.
> - lark-kitchen-v1.jpg — Kitchen. Alt text: Kitchen in the property.
> - lark-balcony-v2.jpg — Balcony. Alt text: Balcony at the property.
>
>
> **One-page brochure**
> Use the first cleared photo above and the portal headline. Put the highlights and the dated terms above the viewing invitation. Use the remaining cleared photos only if they fit at readable size. Verify the broker's public contact route before adding it.
>
> **Four-page brochure**
> Page 1 uses the cover photo and headline. Page 2 groups the interior photos with the highlights. Page 3 uses the plan instructions below or the remaining cleared photos. Page 4 carries the dated terms and viewing invitation. Use the cleared filenames above and keep the edition number in your production files.
>
> **Floor-plan instructions**
> Plan omitted from the agreed scope. Use cleared photos on page 3.
>
>
> For the share card, keep the cover image, short copy and date legible on a phone. The photo list names the cleared files your designer should use. Your team supplies the files, makes the exports and checks final crops, dimension labels and current channel requirements. Keep the private notes out of the finished artwork.
>
> ## Private source index
>
> Source snapshot: LF07-E2.
> - Transaction — MKT-04 row 1.
> - Property type — LAY-02 p 1.
> - Public locality — MKT-04 row 2.
> - 742 sq ft carpet area — AR-03 p 2 row 4.
> - 2 bedrooms — LAY-02 p 1 rooms.
> - Balcony — LAY-02 p 1 B.
> - Separate kitchen — LAY-02 p 1 K.
>
> - lark-living-v2.jpg — rights reference IMG-ACK-11, approved derivative photo-v2.
> - lark-kitchen-v1.jpg — rights reference IMG-ACK-12, approved derivative photo-v1.
> - lark-balcony-v2.jpg — rights reference IMG-ACK-13, approved derivative photo-v2.
>
>
> Please reply with edition 2 and either your acceptance or one consolidated list of corrections. If you plan to change any wording or swap a file before publication, identify the new evidence for that item.
>
> Regards,
> Paper Lantern Listing Desk
