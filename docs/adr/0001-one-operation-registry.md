# 1. One operation registry for people, agents and automation

**Decision.** Every capability is a typed operation in the kernel's registry. The UI, CLI, workflows, remote clients and agents call the same operations; `Effect` plus policy decides what needs asking.

**Why.** The previous app had separate contracts, a fake engine and screen-only features, so agents could not do what people could and the two drifted. One registry gives parity by construction and one place to enforce policy.

**Cost.** Operations must be described well enough for a model to use. Hundreds of tools do not fit in a prompt, so agents get a small core set and `tools.search`.
