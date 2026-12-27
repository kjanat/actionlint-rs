# actionlint-lsp

Use [`LanguageServerSession`](src/protocol/language_server_session.rs) to handle
editor messages and schedule analysis. With
[`CallerDrivenLanguageServer`](src/protocol/caller_driven_language_server.rs),
your event loop calls `handle_message` and `run_scheduled_analysis`.

Enable the `stdio` feature and call [`stdio::serve_stdio`](src/stdio/mod.rs) to
run the server over standard input and output.
