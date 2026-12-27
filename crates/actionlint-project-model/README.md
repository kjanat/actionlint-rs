# actionlint-project-model

Use [`Project::uses_sites`](src/project.rs) to find each `uses:` reference. Look
up its target with `Project::uses_resolution` or its pinned commit with
`Project::resolved_commit`.
