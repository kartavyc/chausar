---
name: change-review
description: Use for reviewing supplied software changes against intended product behavior before release.
---

# Change review

## Trace the changed contract

Read the requirement and supplied changes. Record what callers send, what they receive and which stored values can outlive this release. For each changed default, compare an existing user, a new user and a partially completed action.

1. Follow one ordinary path and one interrupted path through input, state update and visible result. Distinguish a confirmed failure from a hypothesis.
2. Check compatibility with older saved data, repeated clicks, empty values, language changes and failure recovery where relevant. Tie each concern to a specific changed condition.
3. Write the smallest test that distinguishes intended from current behavior. Cite a supplied test if one already covers it.

Return findings ordered by user impact, each with location, trigger, consequence and expected assertion. If no change details are supplied, offer a test plan only. Never claim to have executed tests or modify source.
