# Extra keys in action manifests

The pushed commit holds the action directories at the repository root, next to the workflow files
under `.github/workflows/`. Each workflow runs one composite action through `$/` without a
checkout. Each action holds keys that the runner schema does not declare in one place: the root,
an input, an output, `branding`, `runs`, a run step or a uses step.
