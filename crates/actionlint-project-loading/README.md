# actionlint-project-loading

Find workflows and action manifests with
[`loading::discover_requested_paths`](src/loading/mod.rs). Use
`resolve_references_in_discovered_project` to follow their `uses:` references.
Supply your own file and repository access through
[`host_ports`](src/host_ports/mod.rs).

Enable the `native` feature for the
[file system, Git and HTTP implementations](src/native/mod.rs).
