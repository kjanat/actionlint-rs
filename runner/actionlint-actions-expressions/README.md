# actionlint-actions-expressions

Parse an expression with `syntax::parse_expression` and use
`type_inference::analyze_expression` to check it in context. The
[example](examples/type_and_taint_one_expression.rs) traces a pull request title
into a `run:` script.
