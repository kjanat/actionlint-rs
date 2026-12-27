# Self-repository action references

The pushed commit holds the three action directories at the repository root, next to the three
workflow files under `.github/workflows/`. No workflow checks out the repository.

- `probe-dollar-step-without-checkout.yml` runs `$/probe-self-repository-inner`.
- `probe-dollar-step-and-dollar-in-composite-without-checkout.yml` runs a composite action whose
  step runs `$/probe-self-repository-inner`.
- `probe-dollar-step-and-workspace-path-in-composite-without-checkout.yml` runs a composite
  action whose step runs `./probe-self-repository-inner`.
