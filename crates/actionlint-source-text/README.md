# actionlint-source-text

Use [`SourceText::slice`](src/lib.rs) to read the text covered by a `Span`.
Convert byte offsets to editor positions with `line_column` and back with
`offset_at`, using the same `ColumnUnit` in both calls.
