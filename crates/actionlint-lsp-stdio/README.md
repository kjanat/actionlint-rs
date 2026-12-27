# actionlint-lsp-stdio

The `actionlint lsp` command calls `serve_stdio` with its host and check
settings.
This crate connects the portable `actionlint-lsp` session to standard input and
output, runs analyses on worker threads and writes remote documents to the
project cache.
