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

/// The commit of `upstream/actionlint` in `[bootstrap.repos]` of mise.toml.
const GO_IMPLEMENTATION_COMMIT: &str = "603c16478d8ab8e98119a4743af5b6a55dbcae88";

pub(crate) const fn go_implementation_line(file: &'static str, line: u32) -> RunEffectEvidence {
    RunEffectEvidence::GoImplementation(PinnedSourceLine {
        repository: "kjanat/actionlint",
        commit: GO_IMPLEMENTATION_COMMIT,
        file,
        line,
    })
}
