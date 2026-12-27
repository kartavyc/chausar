---
name: metric-definition
description: Use when a team needs a shared, testable definition of a business metric.
---

# Metric definition

## Define the question

Start with the decision the measure informs. Identify the entity being counted, qualifying event, reporting time zone, window and grain. For a rate, define the numerator and eligible denominator separately.

1. Specify which timestamp controls inclusion and how to handle late arrivals, reversals and repeated events. Name the deduplication key.
2. Map each input to an available field or mark it missing. Keep units and currencies explicit. Distinguish no observations from a measured zero.
3. Supply three test cases covering inclusion, exclusion and one disputed boundary. State the expected classification and reason.

Return a metric card with definition, data sources, exceptions, update timing and unresolved policy choices. Do not make a calculation or publish a number until its inputs are agreed.
