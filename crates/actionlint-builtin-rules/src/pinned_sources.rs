use actionlint_rule_api::{PinnedSourceLine, RunEffectEvidence};

/// The commit of `upstream/actions-runner` in `[bootstrap.repos]` of mise.toml.
const ACTIONS_RUNNER_COMMIT: &str = "34c96b712197f3952e87e3c45135824c8d3b96ab";

pub(crate) const fn actions_runner_line(file: &'static str, line: u32) -> RunEffectEvidence {
    RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
        repository: "actions/runner",
        commit: ACTIONS_RUNNER_COMMIT,
        file,
        line,
    })
}
