---
name: data-audit
description: Use to inspect a supplied table before combining or analysing records.
---

# Data audit

## Establish the unit of one row

Identify the source, date range and intended key. An order, its lines and its payments may have different keys. Record expected columns, types and units. Mask personal details in examples.

1. Compare missing values, explicit zeros and unknown codes. Flag ambiguous dates, mixed currency or inconsistent time zones.
2. Distinguish exact duplicate rows from repeated keys with different attributes. Look for joins that could multiply values or drop unmatched records.
3. Flag impossible sequences and missing reference records. Mark findings based on a sample and specify how to check the whole table.

Return an issue register with column, masked example, likely effect, suggested validation and decision owner. Do not invent counts, merge uncertain matches, delete rows or overwrite the original.
