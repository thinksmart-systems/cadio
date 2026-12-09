# Domain docs

Use a single root `CONTEXT.md` glossary and `docs/adr/` directory. Multiple Cargo
packages share this vocabulary; they do not require a context per crate.

Before exploring an area, read its relevant glossary terms, `docs/architecture.md`,
and affected ADRs. Use glossary vocabulary in tickets, tests, and proposals.
Surface a conflict with an ADR explicitly rather than silently changing it.

If a referenced domain document is missing, continue rather than blocking.
Add a term when it is actually resolved, and add an ADR for a consequential
architectural trade-off, not every implementation detail.

`CONTEXT.md` contains definitions, not plans or code layout. Architecture docs
explain ownership, ADRs retain decision rationale, and OpenSpec owns requirements
and change tasks. Local tracker specs link to OpenSpec instead of duplicating it.
