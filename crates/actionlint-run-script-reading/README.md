# actionlint-run-script-reading

Pass the text of a `run:` step and a `ScriptReaderLanguage` to
[`read_script`](src/script_reading/mod.rs). Inspect the resulting
`ScriptReading` for environment variable access and writes to runner files such
as `GITHUB_OUTPUT`.
