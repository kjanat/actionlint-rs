# actionlint-diagnostics

Use [`Diagnostic`](src/lib.rs) to describe a finding and `Fix` to suggest edits.
Call `plan_fixes` to select fixes and `apply_text_edits` to update the source
text.

Use [`source_text`](src/source_text/mod.rs) to map byte spans to lines and
columns.
