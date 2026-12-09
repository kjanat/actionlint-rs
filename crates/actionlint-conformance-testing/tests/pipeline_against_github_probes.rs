use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use actionlint::diagnostic::Severity;
use actionlint::{InMemoryFileSystem, InMemoryRemoteRepositoryFiles, check_paths};
use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::WorkflowCall;
use actionlint_conformance_testing::reference_conformance::{
    CaseIdentifier, ComparisonContract, InputKind, ReferenceCase, ReferenceExpectation,
    RustVerdict, observe_rust_verdict,
};
use actionlint_host_interfaces::{
    GitError, GitFileMode, GitIgnoreFileMatches, GitListedFile, GitRecordedMode, GitRepository,
    GitWorkingTreeListing,
};
use actionlint_project_model::{
    DocumentId, DocumentKind, DocumentRole, ProjectBuilder, UsesCaller, UsesResolution, UsesSiteId,
};
use actionlint_rule_api::{GithubProbeOutcome, RuleSet, RunEffectEvidence};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubLoadVerdict {
    LoadedTheWorkflow,
    RejectedTheWorkflowFile,
}

struct GithubProbe {
    file_name: &'static str,
    workflow_text: &'static str,
    github_run_id: u64,
    verdict: GithubLoadVerdict,
}

macro_rules! github_probe {
    ($directory:literal, $file_name:literal, $github_run_id:literal, $verdict:ident) => {
        GithubProbe {
            file_name: $file_name,
            workflow_text: include_str!(concat!("../probes/github/", $directory, "/", $file_name)),
            github_run_id: $github_run_id,
            verdict: GithubLoadVerdict::$verdict,
        }
    };
}

const PROBES_FROM_2026_12_08: [GithubProbe; 94] = [
    github_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-flow-sequence-unquoted-expression.yml",
        47998208936,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-flow-sequence-quoted-expression.yml",
        47998212886,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-plain-scalar-colon-space-in-expression-string.yml",
        47998210709,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-repeated-insert-key.yml",
        47998212725,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-unknown-key-under-push.yml",
        48015369372,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-unknown-key-under-workflow-dispatch.yml",
        48015369417,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-null-workflow-dispatch-inputs.yml",
        48015369486,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-cache-mode-at-workflow-root.yml",
        48015369457,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-cache-mode-in-job.yml",
        48015369576,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-event-keys-and-cache-mode",
        "probe-uses-with-spaces.yml",
        48015369409,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-hash-directly-after-flow-sequence.yml",
        48019676923,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-colon-space-in-flow-plain-scalar.yml",
        48019676829,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-bare-exclamation-tag.yml",
        48019676893,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-flow-implicit-key-spanning-lines.yml",
        48019672422,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-question-mark-in-flow-plain-scalar.yml",
        48019674535,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-block-scalar-indentation-zero.yml",
        48019670677,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-yaml-version-1-2-directive.yml",
        48019668652,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-unknown-key-at-workflow-root.yml",
        48019666809,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-leading-document-end-marker.yml",
        48019664823,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-escaped-slash-in-double-quotes.yml",
        48019662883,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-anchor-name-with-dot.yml",
        48019660485,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-colon-at-flow-plain-scalar-start.yml",
        48019658362,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-unknown-directive.yml",
        48019653240,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-value-indicator-without-key.yml",
        48019656116,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-tab-before-comment-line.yml",
        48019651497,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-tab-after-sequence-dash.yml",
        48019649927,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-quoted-true-default-on-boolean-dispatch-input.yml",
        48044199356,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-service-without-image.yml",
        48044195192,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-needs-unknown-job.yml",
        48044197129,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-job-id-of-100-characters.yml",
        48044193334,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-job-container-without-image.yml",
        48044191166,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-job-id-with-double-underscore-prefix.yml",
        48044188839,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-rules",
        "probe-duplicate-step-id-ignoring-case.yml",
        48044186240,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-filter-the-event-lacks.yml",
        48073734649,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-schedule-in-sequence-without-cron.yml",
        48073734843,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-activity-type-the-event-lacks.yml",
        48073734675,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-duplicate-anchor-name.yml",
        48073734549,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-unknown-event-name.yml",
        48073732124,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-undefined-alias.yml",
        48073730015,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-step-key-in-upper-case.yml",
        48073727467,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-schedule-entry-without-cron.yml",
        48073722991,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-schedule-with-null-value.yml",
        48073725270,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-recursive-alias.yml",
        48073720706,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-event-name-twice-ignoring-case.yml",
        48073717966,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-anchors-and-events",
        "probe-alias-to-scalar-where-mapping-is-expected.yml",
        48073715479,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-job-timeout-minutes-zero.yml",
        48074543199,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-empty-needs-sequence.yml",
        48074542911,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-container-credentials-with-username-only.yml",
        48074542895,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-wait-on-step-that-is-not-in-background.yml",
        48074543235,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-wait-with-expression.yml",
        48074542905,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-string-input-with-options.yml",
        48074542919,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-choice-input-with-empty-options.yml",
        48074543043,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-empty-branches-filter.yml",
        48074542904,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-paths-ignore-under-pull-request-review.yml",
        48074542918,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-job-timeout-minutes-negative-fraction.yml",
        48074543371,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-image-version-negation-only.yml",
        48078561793,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-empty-types-filter.yml",
        48078562202,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-empty-runs-on-sequence.yml",
        48074542907,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-schedule-with-unknown-timezone.yml",
        48074538802,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-wait-all-false.yml",
        48074536101,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-job-permissions-write-string.yml",
        48074533405,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-matrix-vector-without-values.yml",
        48074527841,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-unknown-event-name-as-string.yml",
        48074525563,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-unknown-event-name-in-sequence.yml",
        48074522947,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-reusable-workflow-outside-workflows-directory.yml",
        48074520600,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-job-permissions-null.yml",
        48074518610,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-job-container-with-empty-image.yml",
        48074515582,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-load-time-values",
        "probe-matrix-with-empty-include-only.yml",
        48074511989,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-concurrency-queue-max-with-cancel-in-progress.yml",
        48078557610,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-expression-in-background.yml",
        48078554717,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-event-name-in-upper-case-in-sequence.yml",
        48079100282,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-empty-include-next-to-a-vector.yml",
        48080443649,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-job-container-empty-string.yml",
        48080443371,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-image-version-empty-names-and-versions.yml",
        48080443627,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-expression-in-cancel.yml",
        48080443480,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-runner-group-with-empty-labels.yml",
        48080443594,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-empty-schedule-sequence.yml",
        48080438051,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-empty-workflows-filter.yml",
        48080440478,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-empty-workflows-filter-under-push.yml",
        48082096724,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-go-comparison",
        "probe-job-uses-existing-workflow-outside-workflows-directory.yml",
        48080432404,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-input-default-order",
        "probe-input-default-reads-a-later-input-callee.yml",
        48098935442,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-input-default-order",
        "probe-input-default-reads-itself-callee.yml",
        48098935325,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-input-default-order",
        "probe-boolean-input-default-is-a-string-literal-callee.yml",
        48099231572,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-input-default-order",
        "probe-number-input-default-is-a-string-literal-callee.yml",
        48099231498,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-workflow-call-quoted-default",
        "probe-boolean-input-default-is-a-quoted-true-callee.yml",
        48149228053,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-workflow-call-quoted-default",
        "probe-number-input-default-is-a-quoted-five-callee.yml",
        48149228044,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-yaml-second-document",
        "probe-second-document-after-workflow.yml",
        48116403953,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-reference-prefix",
        "probe-dollar-inside.yml",
        48115337569,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-reference-prefix",
        "probe-dot-outside.yml",
        48115334632,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-reference-prefix",
        "probe-dollar-outside.yml",
        48115331376,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-reference-prefix",
        "probe-job-uses-dollar-slash-workflow-outside-workflows-directory.yml",
        48115394330,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-nested-directory",
        "probe-control-inside-workflows-directory.yml",
        48116202845,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-nested-directory",
        "probe-dot-nested-directory.yml",
        48116197570,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-08-reusable-workflow-nested-directory",
        "probe-dollar-nested-directory.yml",
        48116199801,
        RejectedTheWorkflowFile
    ),
];

const PROBES_FROM_2026_12_09: [GithubProbe; 13] = [
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-control.yml",
        48311707743,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-empty-run-name.yml",
        48311706949,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-empty-strategy.yml",
        48311699471,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-flow-mapping-key-with-colon-and-no-value.yml",
        48311699240,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-needs-repeating-a-job-in-other-case.yml",
        48311699174,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-timeout-minutes-infinity.yml",
        48311699330,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-insert-with-empty-key.yml",
        48311699329,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-max-parallel-above-32-bits.yml",
        48311689649,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-max-parallel-hexadecimal-above-32-bits.yml",
        48311692154,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-max-parallel-infinity.yml",
        48311694364,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
        "probe-insert-repeating-a-literal-key.yml",
        48311696500,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-yaml-anchor-plus-and-byte-order-mark",
        "probe-anchor-name-with-plus.yml",
        48310606447,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-yaml-anchor-plus-and-byte-order-mark",
        "probe-byte-order-mark-before-the-first-key.yml",
        48310609151,
        LoadedTheWorkflow
    ),
];

const GITHUB_PROBE_RUNS: &str = "https://github.com/kjanat/action-ref-lab/actions/runs/";

/// Probe files whose load verdict the pipeline does not reach yet.
const LOAD_VERDICTS_THE_PIPELINE_MISSES: [(&str, u64); 0] = [];

const STRUCTURE_AND_REFERENCE_PROBES_FROM_2026_12_09: [GithubProbe; 17] = [
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-defaults.yml",
        48312775335,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-event-configuration.yml",
        48312757284,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-job-outputs.yml",
        48312760541,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-job.yml",
        48312763471,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-schedule-entry.yml",
        48312765860,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-step.yml",
        48312768009,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-expression-as-workflow-dispatch-input.yml",
        48312770602,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-expression-in-structural-position",
        "probe-string-as-event-configuration.yml",
        48312773149,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-job-uses-forms",
        "probe-job-uses-builtin-name.yml",
        48312818464,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-job-uses-forms",
        "probe-job-uses-container-image.yml",
        48312820591,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-job-uses-forms",
        "probe-job-uses-whitespace-in-repository-path.yml",
        48312822488,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-step-uses-builtin-name-with-ref.yml",
        48312792227,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-step-uses-builtin-name.yml",
        48312788730,
        RejectedTheWorkflowFile
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-step-uses-path-leaving-the-repository.yml",
        48312792283,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-uses-colon-in-repository-path.yml",
        48312792220,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-uses-dot-segment-in-repository-path.yml",
        48312792372,
        LoadedTheWorkflow
    ),
    github_probe!(
        "2026-12-09-unresolvable-repository-references",
        "probe-uses-whitespace-in-git-ref.yml",
        48312792196,
        LoadedTheWorkflow
    ),
];

fn load_verdict_of_the_pipeline(probe: &GithubProbe) -> GithubLoadVerdict {
    let case = ReferenceCase {
        identifier: CaseIdentifier::new(probe.file_name),
        input: probe.workflow_text.to_owned(),
        input_kind: InputKind::Workflow,
        reference_expectation: ReferenceExpectation::Accepted,
        contract: ComparisonContract::Acceptance,
    };
    match observe_rust_verdict(&case).unwrap() {
        RustVerdict::Accepted => GithubLoadVerdict::LoadedTheWorkflow,
        RustVerdict::Rejected(problems) => {
            assert!(!problems.is_empty(), "{}", probe.file_name);
            GithubLoadVerdict::RejectedTheWorkflowFile
        }
        RustVerdict::Panicked => panic!("{} panicked", probe.file_name),
    }
}

#[test]
fn the_pipeline_loads_and_rejects_the_workflows_github_did() {
    let disagreements: BTreeSet<(&str, u64)> = PROBES_FROM_2026_12_08
        .iter()
        .chain(&PROBES_FROM_2026_12_09)
        .chain(&STRUCTURE_AND_REFERENCE_PROBES_FROM_2026_12_09)
        .filter(|probe| load_verdict_of_the_pipeline(probe) != probe.verdict)
        .map(|probe| (probe.file_name, probe.github_run_id))
        .collect();
    let known: BTreeSet<(&str, u64)> = LOAD_VERDICTS_THE_PIPELINE_MISSES.into_iter().collect();
    let run_links = |probes: &BTreeSet<(&str, u64)>| -> Vec<String> {
        probes
            .iter()
            .map(|(file_name, run)| format!("{file_name}: {GITHUB_PROBE_RUNS}{run}"))
            .collect()
    };
    assert!(
        disagreements == known,
        "the pipeline misses the GitHub verdict of {:#?}, and these known misses are gone: {:#?}",
        run_links(&disagreements.difference(&known).copied().collect()),
        run_links(&known.difference(&disagreements).copied().collect())
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubCallVerdict {
    RanTheCall,
    FailedToStartTheCall,
    FailedBeforeAnyJobRan,
    RejectedTheCallerFile,
}

struct GithubCallProbe {
    caller: &'static str,
    github_run_id: u64,
    verdict: GithubCallVerdict,
}

const REUSABLE_WORKFLOW_CALL_PROBES_DIRECTORY: &str = "2026-12-08-reusable-workflow-calls";

const REUSABLE_WORKFLOW_CALL_PROBES: [GithubCallProbe; 10] = [
    GithubCallProbe {
        caller: "probe-call-cycle.yml",
        github_run_id: 48126720990,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-a-word.yml",
        github_run_id: 48126721576,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-boolean-input-given-a-quoted-word.yml",
        github_run_id: 48126721506,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-null-value-for-number-input.yml",
        github_run_id: 48126721104,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-null-value-for-boolean-input.yml",
        github_run_id: 48126721605,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-permissions-through-intermediate.yml",
        github_run_id: 48126721520,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-null-value-for-string-input.yml",
        github_run_id: 48126721106,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-null-literal-for-string-input.yml",
        github_run_id: 48126721239,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-tilde-for-string-input.yml",
        github_run_id: 48126721445,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-boolean-input-given-yes.yml",
        github_run_id: 48126721185,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
];

fn probe_directory_files(directory: &str) -> Vec<(String, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("probes/github")
        .join(directory);
    let mut files: Vec<(String, String)> = std::fs::read_dir(&path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                std::fs::read_to_string(entry.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

fn call_fails_in_the_pipeline(files: &[(String, String)], caller: &str) -> bool {
    let mut builder = ProjectBuilder::new();
    let documents: Vec<(String, DocumentId)> = files
        .iter()
        .map(|(name, text)| {
            let path = format!(".github/workflows/{name}");
            let document = builder
                .add_document(
                    path.as_str(),
                    text.as_str(),
                    DocumentKind::Workflow,
                    DocumentRole::WorkflowInWorkflowsDirectory,
                )
                .unwrap();
            (format!("./{path}"), document)
        })
        .collect();
    let calls: Vec<(UsesSiteId, UsesResolution)> = builder
        .uses_sites()
        .iter()
        .filter(|site| matches!(site.caller, UsesCaller::Job(_)))
        .map(|site| {
            let resolution = documents
                .iter()
                .find(|(path, _)| *path == site.specification.text.value)
                .map_or(UsesResolution::LocalWorkflowFileMissing, |(_, document)| {
                    UsesResolution::ReusableWorkflow(*document)
                });
            (site.id, resolution)
        })
        .collect();
    for (site, resolution) in calls {
        builder.resolve_uses(site, resolution).unwrap();
    }
    let project = builder.build();
    let caller_source = documents
        .iter()
        .find(|(path, _)| *path == format!("./.github/workflows/{caller}"))
        .map(|(_, document)| document.source())
        .unwrap();
    let rules = RuleSet::new().with_rule(WorkflowCall).unwrap();
    analyze(&project, &rules)
        .diagnostics
        .iter()
        .any(|diagnostic| {
            diagnostic.severity() == Severity::Error
                && (diagnostic.origin().source == caller_source
                    || diagnostic
                        .reported_through()
                        .iter()
                        .any(|location| location.source == caller_source))
        })
}

fn disagreements_with_github(directory: &str, probes: &[GithubCallProbe]) -> Vec<String> {
    let files = probe_directory_files(directory);
    probes
        .iter()
        .filter(|probe| {
            call_fails_in_the_pipeline(&files, probe.caller)
                != (probe.verdict != GithubCallVerdict::RanTheCall)
        })
        .map(|probe| {
            format!(
                "{} (GitHub run {}: {:?})",
                probe.caller, probe.github_run_id, probe.verdict
            )
        })
        .collect()
}

#[test]
fn the_pipeline_fails_the_reusable_workflow_calls_github_did_with_every_probe_file_in_one_project()
{
    assert_eq!(
        disagreements_with_github(
            REUSABLE_WORKFLOW_CALL_PROBES_DIRECTORY,
            &REUSABLE_WORKFLOW_CALL_PROBES
        ),
        Vec::<String>::new()
    );
}

const REUSABLE_WORKFLOW_CALL_CONTRACT_PROBES_DIRECTORY: &str =
    "2026-12-08-reusable-workflow-call-contracts";

const REUSABLE_WORKFLOW_CALL_CONTRACT_PROBES: [GithubCallProbe; 14] = [
    GithubCallProbe {
        caller: "probe-call-of-a-missing-workflow-file.yml",
        github_run_id: 48144513722,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
    GithubCallProbe {
        caller: "probe-call-of-a-push-only-workflow.yml",
        github_run_id: 48144513713,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
    GithubCallProbe {
        caller: "probe-boolean-input-given-expression-string-true.yml",
        github_run_id: 48144514215,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-boolean-input-given-quoted-true.yml",
        github_run_id: 48144514075,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-expression-string-five.yml",
        github_run_id: 48144514152,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-quoted-five.yml",
        github_run_id: 48144514241,
        verdict: GithubCallVerdict::FailedToStartTheCall,
    },
    GithubCallProbe {
        caller: "probe-boolean-input-given-expression-one.yml",
        github_run_id: 48144514272,
        verdict: GithubCallVerdict::FailedBeforeAnyJobRan,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-a-formatted-word.yml",
        github_run_id: 48144514285,
        verdict: GithubCallVerdict::FailedBeforeAnyJobRan,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-expression-true.yml",
        github_run_id: 48144514122,
        verdict: GithubCallVerdict::FailedBeforeAnyJobRan,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-five-point-five.yml",
        github_run_id: 48144514489,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-string-input-given-expression-five.yml",
        github_run_id: 48144514188,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-string-input-given-expression-true.yml",
        github_run_id: 48144514176,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-chain-of-ten-workflows.yml",
        github_run_id: 48144514985,
        verdict: GithubCallVerdict::RanTheCall,
    },
    GithubCallProbe {
        caller: "probe-chain-of-eleven-workflows.yml",
        github_run_id: 48144514975,
        verdict: GithubCallVerdict::RanTheCall,
    },
];

#[test]
fn the_pipeline_fails_the_call_contracts_github_did_with_every_probe_file_in_one_project() {
    assert_eq!(
        disagreements_with_github(
            REUSABLE_WORKFLOW_CALL_CONTRACT_PROBES_DIRECTORY,
            &REUSABLE_WORKFLOW_CALL_CONTRACT_PROBES
        ),
        Vec::<String>::new()
    );
}

const CONTEXT_STRING_FOR_NUMBER_INPUT_PROBES_DIRECTORY: &str =
    "2026-12-08-reusable-workflow-context-string-for-number-input";

const CONTEXT_STRING_FOR_NUMBER_INPUT_PROBES: [GithubCallProbe; 2] = [
    GithubCallProbe {
        caller: "probe-number-input-given-github-run-number.yml",
        github_run_id: 48147929962,
        verdict: GithubCallVerdict::FailedBeforeAnyJobRan,
    },
    GithubCallProbe {
        caller: "probe-number-input-given-from-json-of-github-run-number.yml",
        github_run_id: 48147929923,
        verdict: GithubCallVerdict::RanTheCall,
    },
];

#[test]
fn the_pipeline_fails_a_context_string_for_a_number_input_as_github_did() {
    assert_eq!(
        disagreements_with_github(
            CONTEXT_STRING_FOR_NUMBER_INPUT_PROBES_DIRECTORY,
            &CONTEXT_STRING_FOR_NUMBER_INPUT_PROBES
        ),
        Vec::<String>::new()
    );
}

const WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBES_DIRECTORY: &str =
    "2026-12-09-workflow-env-in-a-called-workflow";

const WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBES: [GithubCallProbe; 1] = [GithubCallProbe {
    caller: "probe-workflow-env-in-a-called-workflow.yml",
    github_run_id: 48316837617,
    verdict: GithubCallVerdict::RanTheCall,
}];

#[test]
fn the_pipeline_runs_the_call_that_shows_a_called_workflow_without_the_caller_env() {
    assert_eq!(
        disagreements_with_github(
            WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBES_DIRECTORY,
            &WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBES
        ),
        Vec::<String>::new()
    );
}

const REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBES_DIRECTORY: &str =
    "2026-12-08-reusable-workflow-chain-depth";

const REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBES: [GithubCallProbe; 3] = [
    GithubCallProbe {
        caller: "probe-chain-of-twelve-workflows.yml",
        github_run_id: 48144891352,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
    GithubCallProbe {
        caller: "probe-chain-of-twenty-workflows.yml",
        github_run_id: 48144891077,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
    GithubCallProbe {
        caller: "probe-chain-of-fifty-workflows.yml",
        github_run_id: 48144891064,
        verdict: GithubCallVerdict::RejectedTheCallerFile,
    },
];

#[test]
fn the_pipeline_rejects_the_call_chains_github_did_with_every_probe_file_in_one_project() {
    assert_eq!(
        disagreements_with_github(
            REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBES_DIRECTORY,
            &REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBES
        ),
        Vec::<String>::new()
    );
}

const RUN_EFFECT_PROBES_DIRECTORY: &str = "2026-12-08-run-effect-evidence";

const RUN_EFFECT_PROBE_FILES_AT_THE_REPOSITORY_ROOT: [&str; 1] =
    ["probe-docker-step-action/action.yml"];

const RUN_EFFECT_PROBE_REPOSITORY: &str = "probe-repository";

const RUN_EFFECT_PROBE_ACTION_MANIFEST_FINDINGS: [(&str, &[(Severity, &str)]); 4] = [
    (
        ".github/workflows/probe-empty-action-manifest-action/action.yml",
        &[(Severity::Error, "syntax-check/no-yaml-document")],
    ),
    (
        ".github/workflows/probe-execution-file-missing-action/action.yml",
        &[(Severity::Error, "missing-file/execution-file-missing")],
    ),
    (
        ".github/workflows/probe-invalid-container-image-action/action.yml",
        &[(
            Severity::Warning,
            "syntax-check/container-image-without-docker-prefix",
        )],
    ),
    (
        "probe-docker-step-action/action.yml",
        &[
            (
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-docker-daemon",
            ),
            (
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            ),
        ],
    ),
];

struct GithubRunEffectProbe {
    workflow_file: &'static str,
    github_run_id: u64,
    outcome: GithubProbeOutcome,
    findings: &'static [(Severity, &'static str)],
}

const RUN_EFFECT_PROBES: [GithubRunEffectProbe; 79] = [
    GithubRunEffectProbe {
        workflow_file: "probe-background-inside-parallel-group.yml",
        github_run_id: 48170481975,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Information,
            "parallel-steps/background-inside-parallel-group",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cancel-inside-parallel-group.yml",
        github_run_id: 48170429597,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-empty-list-item.yml",
        github_run_id: 48170481771,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-minute-out-of-range.yml",
        github_run_id: 48170432262,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-range-starts-after-end.yml",
        github_run_id: 48170458367,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-step-size-zero.yml",
        github_run_id: 48170413174,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-unknown-month-name.yml",
        github_run_id: 48170435222,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-with-four-fields.yml",
        github_run_id: 48170461049,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cron-with-six-fields.yml",
        github_run_id: 48170426153,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-in-skipped-job.yml",
        github_run_id: 48170482504,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[
            (Severity::Warning, "if-cond/constant-false-condition"),
            (
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            ),
        ],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-in-skipped-step.yml",
        github_run_id: 48170482314,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[
            (Severity::Warning, "if-cond/constant-false-condition"),
            (
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            ),
        ],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-on-ubuntu-slim.yml",
        github_run_id: 48170481891,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-on-windows.yml",
        github_run_id: 48170482662,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-with-job-continue-on-error.yml",
        github_run_id: 48170481459,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-action-call-with-step-continue-on-error.yml",
        github_run_id: 48170485757,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-step-on-macos.yml",
        github_run_id: 48170481700,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-docker-step-on-windows.yml",
        github_run_id: 48170482143,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-empty-action-manifest.yml",
        github_run_id: 48170481751,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-execution-file-missing.yml",
        github_run_id: 48170481885,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-at-brace-in-tag.yml",
        github_run_id: 48170482133,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-component-ending-with-lock-in-tag.yml",
        github_run_id: 48170482261,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-component-starting-with-dot-in-tag.yml",
        github_run_id: 48170481814,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-consecutive-dots-in-tag.yml",
        github_run_id: 48170482340,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-consecutive-slashes-in-path.yml",
        github_run_id: 48170482074,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-consecutive-slashes-in-tag.yml",
        github_run_id: 48170481549,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-control-character-in-tag.yml",
        github_run_id: 48170482031,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-dot-segment-in-path.yml",
        github_run_id: 48170481725,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-empty-character-class.yml",
        github_run_id: 48170403479,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-escaped-backslash-in-tag.yml",
        github_run_id: 48170481910,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-leading-slash-in-path.yml",
        github_run_id: 48170481791,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-leading-slash-in-tag.yml",
        github_run_id: 48170482410,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-leading-space-in-path.yml",
        github_run_id: 48170482057,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-line-break.yml",
        github_run_id: 48170481746,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-nothing-after-negation.yml",
        github_run_id: 48170481781,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-only-plus.yml",
        github_run_id: 48170482091,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-plus-after-wildcard.yml",
        github_run_id: 48170415284,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-question-mark-after-wildcard.yml",
        github_run_id: 48170463521,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-range-of-letter-and-digit.yml",
        github_run_id: 48170471011,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-range-without-end.yml",
        github_run_id: 48170449408,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-reversed-range.yml",
        github_run_id: 48170473061,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-single-character-class.yml",
        github_run_id: 48170482151,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-tilde-in-tag.yml",
        github_run_id: 48170482039,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-trailing-dot-in-tag.yml",
        github_run_id: 48170481815,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-trailing-slash-in-path.yml",
        github_run_id: 48170482404,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-trailing-slash-in-tag.yml",
        github_run_id: 48170482302,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-underscore-in-character-class.yml",
        github_run_id: 48170417284,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-unescaped-backslash-in-tag.yml",
        github_run_id: 48170482537,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-filter-pattern-unterminated-character-class.yml",
        github_run_id: 48170395248,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "glob/invalid-filter-pattern")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-format-placeholder-without-closing-brace.yml",
        github_run_id: 48170482015,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "expression-call/format-placeholder")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-input-not-declared-by-workflow.yml",
        github_run_id: 48170482531,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "workflow-call/input-not-declared-by-workflow",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-invalid-container-image.yml",
        github_run_id: 48170481954,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-invalid-json-argument.yml",
        github_run_id: 48170482751,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "expression-call/invalid-json")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-job-container-on-macos.yml",
        github_run_id: 48170481907,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-job-container-on-windows.yml",
        github_run_id: 48170482065,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-job-with-empty-steps.yml",
        github_run_id: 48170466501,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "empty-job/job-without-steps")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-job-without-steps-key.yml",
        github_run_id: 48170475412,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "empty-job/job-without-steps")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-models-permission-write.yml",
        github_run_id: 48170477815,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "permissions/invalid-permission-level")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-nested-parallel-group.yml",
        github_run_id: 48170419720,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "parallel-steps/nested-parallel-group")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-permission-level-admin.yml",
        github_run_id: 48170452539,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "permissions/invalid-permission-level")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-required-input-not-supplied.yml",
        github_run_id: 48170482094,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(Severity::Error, "workflow-call/required-input-not-supplied")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-required-secret-not-supplied.yml",
        github_run_id: 48170482082,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "workflow-call/required-secret-not-supplied",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-reusable-workflow-not-a-yaml-file.yml",
        github_run_id: 48170455595,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "reusable-workflow-path/reusable-workflow-not-a-yaml-file",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-runner-group-with-unknown-prefix.yml",
        github_run_id: 48170437825,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "runner-label/invalid-runner-group-name")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-runner-group-without-name.yml",
        github_run_id: 48170439944,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "runner-label/invalid-runner-group-name")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-script-without-executable-bit.yml",
        github_run_id: 48170482060,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "executable-bit/script-without-executable-bit",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-secret-not-declared-by-workflow.yml",
        github_run_id: 48170481765,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "workflow-call/secret-not-declared-by-workflow",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-service-container-on-windows.yml",
        github_run_id: 48170482072,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-step-with-run-and-uses.yml",
        github_run_id: 48170406023,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/ambiguous-step-kind")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-step-without-run-or-uses.yml",
        github_run_id: 48170410915,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/missing-one-of-keys")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unavailable-context.yml",
        github_run_id: 48170446520,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "context-availability/unavailable-context")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unavailable-function.yml",
        github_run_id: 48170422742,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "context-availability/unavailable-function")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-permission-scope.yml",
        github_run_id: 48170443958,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "permissions/unknown-permission-scope")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-variable.yml",
        github_run_id: 48170468823,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "expression-reference/unknown-variable")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wait-inside-parallel-group.yml",
        github_run_id: 48170398020,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wait-on-itself.yml",
        github_run_id: 48170408150,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "parallel-steps/step-references-itself")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wait-on-reserved-step-id.yml",
        github_run_id: 48170441885,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "parallel-steps/reference-to-reserved-step-id",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wait-on-unknown-step.yml",
        github_run_id: 48170400918,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "parallel-steps/reference-to-unknown-step")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wrong-input-type-call-in-skipped-job.yml",
        github_run_id: 48170481755,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[
            (Severity::Warning, "if-cond/constant-false-condition"),
            (
                Severity::Error,
                "workflow-call/input-value-does-not-match-input-type",
            ),
        ],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-wrong-input-type-call.yml",
        github_run_id: 48170481886,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "workflow-call/input-value-does-not-match-input-type",
        )],
    },
];

fn probe_files_below(directory: &Path, prefix: &str, files: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().into_string().unwrap());
        if entry.file_type().unwrap().is_dir() {
            probe_files_below(&entry.path(), &format!("{name}/"), files);
        } else {
            files.push((name, std::fs::read_to_string(entry.path()).unwrap()));
        }
    }
}

fn run_effect_probe_files_at_their_pushed_paths() -> Vec<(String, String)> {
    let mut files = Vec::new();
    probe_files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("probes/github")
            .join(RUN_EFFECT_PROBES_DIRECTORY),
        "",
        &mut files,
    );
    let mut pushed: Vec<(String, String)> = files
        .into_iter()
        .map(|(path, text)| {
            if RUN_EFFECT_PROBE_FILES_AT_THE_REPOSITORY_ROOT.contains(&path.as_str()) {
                (path, text)
            } else {
                (format!(".github/workflows/{path}"), text)
            }
        })
        .collect();
    pushed.sort();
    pushed
}

struct EveryFileTrackedWithoutExecutableBit {
    paths: Vec<String>,
}

impl GitRepository for EveryFileTrackedWithoutExecutableBit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(
            self.paths
                .iter()
                .map(|path| GitListedFile {
                    path: path.clone(),
                    recorded_mode: GitRecordedMode::Tracked(GitFileMode::RegularFile),
                })
                .collect(),
        ))
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    }
}

fn run_effect_findings_by_pushed_path() -> BTreeMap<String, Vec<(Severity, String)>> {
    let files = run_effect_probe_files_at_their_pushed_paths();
    let file_system = files
        .iter()
        .fold(InMemoryFileSystem::new(), |file_system, (path, text)| {
            file_system.with_file(
                &format!("{RUN_EFFECT_PROBE_REPOSITORY}/{path}"),
                text.as_str(),
            )
        });
    let git = EveryFileTrackedWithoutExecutableBit {
        paths: files.into_iter().map(|(path, _)| path).collect(),
    };
    let checked = check_paths(
        &file_system,
        &git,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from(RUN_EFFECT_PROBE_REPOSITORY)],
    )
    .unwrap();
    let repository = format!("{RUN_EFFECT_PROBE_REPOSITORY}/");
    let mut findings: BTreeMap<String, Vec<(Severity, String)>> = BTreeMap::new();
    for checked in &checked {
        for diagnostic in &checked.analysis.diagnostics {
            let files: BTreeSet<&str> = std::iter::once(diagnostic.origin())
                .chain(diagnostic.reported_through().iter().copied())
                .filter_map(|location| checked.project.source(location.source))
                .filter_map(|source| source.name().strip_prefix(repository.as_str()))
                .collect();
            for file in files {
                findings.entry(file.to_owned()).or_default().push((
                    diagnostic.severity(),
                    format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                ));
            }
        }
    }
    for reported in findings.values_mut() {
        reported.sort();
    }
    findings
}

#[test]
fn the_pipeline_reports_the_run_effects_github_measured_with_every_probe_file_in_one_project() {
    let mut findings = run_effect_findings_by_pushed_path();
    let disagreements: Vec<String> = RUN_EFFECT_PROBES
        .iter()
        .filter_map(|probe| {
            let reported = findings
                .remove(&format!(".github/workflows/{}", probe.workflow_file))
                .unwrap_or_default();
            let mut expected: Vec<(Severity, String)> = probe
                .findings
                .iter()
                .map(|(severity, code)| (*severity, (*code).to_owned()))
                .collect();
            expected.sort();
            (reported != expected).then(|| {
                format!(
                    "{} (GitHub run {}: {}): the pipeline reported {reported:?}",
                    probe.workflow_file,
                    probe.github_run_id,
                    probe.outcome.description()
                )
            })
        })
        .collect();
    assert_eq!(disagreements, Vec::<String>::new());
    let action_manifest_findings: BTreeMap<String, Vec<(Severity, String)>> =
        RUN_EFFECT_PROBE_ACTION_MANIFEST_FINDINGS
            .iter()
            .map(|(path, reported)| {
                (
                    (*path).to_owned(),
                    reported
                        .iter()
                        .map(|(severity, code)| (*severity, (*code).to_owned()))
                        .collect(),
                )
            })
            .collect();
    assert_eq!(findings, action_manifest_findings);
}

#[test]
fn every_run_effect_probe_workflow_names_its_github_run() {
    let unrecorded: Vec<String> = run_effect_probe_files_at_their_pushed_paths()
        .into_iter()
        .filter(|(_, text)| text.contains("branches: ['probe/**']"))
        .filter_map(|(path, _)| {
            let file = path.strip_prefix(".github/workflows/")?.to_owned();
            (!RUN_EFFECT_PROBES
                .iter()
                .any(|probe| probe.workflow_file == file))
            .then_some(file)
        })
        .collect();
    assert_eq!(unrecorded, Vec::<String>::new());
}

#[test]
fn every_builtin_measurement_of_a_run_effect_probe_matches_its_recorded_run() {
    let rules = actionlint::builtin_rule_set().unwrap();
    let mismatches: Vec<String> = rules
        .declarations()
        .iter()
        .flat_map(|declaration| declaration.codes().iter())
        .filter_map(|declared| match declared.effect_on_github_run.evidence() {
            Some(RunEffectEvidence::MeasuredOnGithub { measurements }) => Some(measurements),
            _ => None,
        })
        .flatten()
        .filter_map(|measurement| {
            let file = measurement
                .workflow_file
                .strip_prefix(".github/workflows/")?;
            let probe = RUN_EFFECT_PROBES
                .iter()
                .find(|probe| probe.github_run_id == measurement.run)?;
            (probe.workflow_file != file || probe.outcome != measurement.outcome).then(|| {
                format!(
                    "{}: the evidence says {} of {file}, the probe row says {} of {}",
                    measurement.run_link(),
                    measurement.outcome.description(),
                    probe.outcome.description(),
                    probe.workflow_file
                )
            })
        })
        .collect();
    assert_eq!(mismatches, Vec::<String>::new());
}

const INVALID_SHELL_OPTION_PROBES_DIRECTORY: &str = "2026-12-09-invalid-shell-option";

const INVALID_SHELL_OPTION_PROBES: [GithubRunEffectProbe; 7] = [
    GithubRunEffectProbe {
        workflow_file: "probe-bash-long-option-after-short-option.yml",
        github_run_id: 48307322249,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "shell-name/long-shell-option-after-short-option",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-set-option-value-with-dash-in-defaults.yml",
        github_run_id: 48307322343,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-set-option-value-with-dash.yml",
        github_run_id: 48307322294,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-unknown-long-option.yml",
        github_run_id: 48307322201,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/unknown-shell-option")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-unknown-shopt-option.yml",
        github_run_id: 48307322276,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-unknown-short-option.yml",
        github_run_id: 48307322284,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/unknown-shell-option")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-valid-options.yml",
        github_run_id: 48307322250,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
];

fn run_effect_findings_of_probe_directory(
    directory: &str,
) -> BTreeMap<String, Vec<(Severity, String)>> {
    let repository = "probe-directory-repository";
    let files: Vec<(String, String)> = probe_directory_files(directory)
        .into_iter()
        .map(|(name, text)| (format!(".github/workflows/{name}"), text))
        .collect();
    let file_system = files
        .iter()
        .fold(InMemoryFileSystem::new(), |file_system, (path, text)| {
            file_system.with_file(&format!("{repository}/{path}"), text.as_str())
        });
    let git = EveryFileTrackedWithoutExecutableBit {
        paths: files.iter().map(|(path, _)| path.clone()).collect(),
    };
    let checked = check_paths(
        &file_system,
        &git,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from(repository)],
    )
    .unwrap();
    let mut reported: BTreeMap<String, Vec<(Severity, String)>> = files
        .iter()
        .filter_map(|(path, _)| path.strip_prefix(".github/workflows/"))
        .map(|file| (file.to_owned(), Vec::new()))
        .collect();
    let prefix = format!("{repository}/.github/workflows/");
    for checked in &checked {
        for diagnostic in &checked.analysis.diagnostics {
            let file = checked
                .project
                .source(diagnostic.origin().source)
                .and_then(|source| source.name().strip_prefix(prefix.as_str()))
                .unwrap()
                .to_owned();
            reported.entry(file).or_default().push((
                diagnostic.severity(),
                format!("{}/{}", diagnostic.rule(), diagnostic.code()),
            ));
        }
    }
    for findings in reported.values_mut() {
        findings.sort();
    }
    reported
}

fn recorded_run_effect_findings(
    probes: &[GithubRunEffectProbe],
) -> BTreeMap<String, Vec<(Severity, String)>> {
    probes
        .iter()
        .map(|probe| {
            let mut findings: Vec<(Severity, String)> = probe
                .findings
                .iter()
                .map(|(severity, code)| (*severity, (*code).to_owned()))
                .collect();
            findings.sort();
            (probe.workflow_file.to_owned(), findings)
        })
        .collect()
}

#[test]
fn the_pipeline_reports_the_shell_options_that_stopped_bash_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(INVALID_SHELL_OPTION_PROBES_DIRECTORY),
        recorded_run_effect_findings(&INVALID_SHELL_OPTION_PROBES)
    );
}

const SHELL_OPTION_WITHOUT_ITS_VALUE_PROBES_DIRECTORY: &str =
    "2026-12-09-shell-option-without-its-value";

const SHELL_OPTION_WITHOUT_ITS_VALUE_PROBES: [GithubRunEffectProbe; 2] = [
    GithubRunEffectProbe {
        workflow_file: "probe-bash-script-path-as-set-option-value.yml",
        github_run_id: 48315174975,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-bash-set-option-after-the-script-path.yml",
        github_run_id: 48315174988,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(Severity::Error, "shell-name/missing-shell-option-value")],
    },
];

#[test]
fn the_pipeline_reports_the_shell_options_that_left_bash_without_its_script_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(SHELL_OPTION_WITHOUT_ITS_VALUE_PROBES_DIRECTORY),
        recorded_run_effect_findings(&SHELL_OPTION_WITHOUT_ITS_VALUE_PROBES)
    );
}

const CONCURRENCY_FROM_AN_EXPRESSION_PROBES_DIRECTORY: &str =
    "2026-12-09-concurrency-queue-max-with-cancel-in-progress-from-an-expression";

const CONCURRENCY_FROM_AN_EXPRESSION_PROBES: [GithubRunEffectProbe; 3] = [
    GithubRunEffectProbe {
        workflow_file: "probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml",
        github_run_id: 48323965210,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml",
        github_run_id: 48323965177,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml",
        github_run_id: 48323965175,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
        )],
    },
];

#[test]
fn the_pipeline_reports_the_concurrency_expressions_that_failed_the_run_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(CONCURRENCY_FROM_AN_EXPRESSION_PROBES_DIRECTORY),
        recorded_run_effect_findings(&CONCURRENCY_FROM_AN_EXPRESSION_PROBES)
    );
}

const LOCAL_ACTION_PATH_CASE_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-local-action-case-differs-on-ubuntu.yml",
        github_run_id: 48324342250,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "missing-local-action/local-action-directory-case-differs",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-local-action-case-differs-on-windows.yml",
        github_run_id: 48324341975,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-local-action-case-matches-on-ubuntu.yml",
        github_run_id: 48324342242,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-local-action-case-matches-on-windows.yml",
        github_run_id: 48324342254,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
];

#[test]
fn the_pipeline_reports_the_local_action_case_that_failed_the_step_on_github() {
    let directory = "2026-12-09-local-action-path-case";
    let repository = "probe-directory-repository";
    let action_path = "probe-case-action/action.yml";
    let mut files: Vec<(String, String)> = probe_directory_files_without_subdirectories(directory)
        .into_iter()
        .filter(|(name, _)| name.ends_with(".yml"))
        .map(|(name, text)| (format!(".github/workflows/{name}"), text))
        .collect();
    files.push((
        action_path.to_owned(),
        include_str!(
            "../probes/github/2026-12-09-local-action-path-case/probe-case-action/action.yml"
        )
        .to_owned(),
    ));
    let file_system = files
        .iter()
        .fold(InMemoryFileSystem::new(), |file_system, (path, text)| {
            file_system.with_file(&format!("{repository}/{path}"), text.as_str())
        });
    let git = EveryFileTrackedWithoutExecutableBit {
        paths: files.iter().map(|(path, _)| path.clone()).collect(),
    };
    let checked = check_paths(
        &file_system,
        &git,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from(repository)],
    )
    .unwrap();
    let prefix = format!("{repository}/.github/workflows/");
    let mut reported: BTreeMap<String, Vec<(Severity, String)>> = files
        .iter()
        .filter_map(|(path, _)| path.strip_prefix(".github/workflows/"))
        .map(|file| (file.to_owned(), Vec::new()))
        .collect();
    for checked in &checked {
        for diagnostic in &checked.analysis.diagnostics {
            let source = checked.project.source(diagnostic.origin().source).unwrap();
            let file = source
                .name()
                .strip_prefix(prefix.as_str())
                .unwrap()
                .to_owned();
            reported.entry(file).or_default().push((
                diagnostic.severity(),
                format!("{}/{}", diagnostic.rule(), diagnostic.code()),
            ));
        }
    }
    assert_eq!(
        reported,
        recorded_run_effect_findings(&LOCAL_ACTION_PATH_CASE_PROBES)
    );
}

fn probe_directory_files_without_subdirectories(directory: &str) -> Vec<(String, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("probes/github")
        .join(directory);
    let mut files: Vec<(String, String)> = std::fs::read_dir(&path)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| {
            (
                entry.file_name().into_string().unwrap(),
                std::fs::read_to_string(entry.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

const MAX_PARALLEL_RANGE_PROBES_DIRECTORY: &str = "2026-12-09-max-parallel-range";

const MAX_PARALLEL_RANGE_PROBES: [GithubRunEffectProbe; 6] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control.yml",
        github_run_id: 48326249637,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-max-parallel-above-31-bits.yml",
        github_run_id: 48326243455,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-max-parallel-largest-32-bit-value.yml",
        github_run_id: 48326246574,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-max-parallel-negative-above-32-bits.yml",
        github_run_id: 48326234283,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-max-parallel-negative-infinity.yml",
        github_run_id: 48326237300,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-max-parallel-not-a-number.yml",
        github_run_id: 48326240551,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
    },
];

#[test]
fn the_pipeline_rejects_the_max_parallel_values_github_rejected() {
    assert_eq!(
        run_effect_findings_of_probe_directory(MAX_PARALLEL_RANGE_PROBES_DIRECTORY),
        recorded_run_effect_findings(&MAX_PARALLEL_RANGE_PROBES)
    );
}

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBES_DIRECTORY: &str =
    "2026-12-09-empty-inserted-key-outside-the-workflow-env";

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBES: [GithubRunEffectProbe; 3] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control.yml",
        github_run_id: 48326232650,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-empty-inserted-key-in-job-env.yml",
        github_run_id: 48326233042,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-empty-inserted-key-in-step-env.yml",
        github_run_id: 48326233111,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )],
    },
];

#[test]
fn the_pipeline_reports_the_empty_inserted_keys_that_failed_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(
            EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBES_DIRECTORY
        ),
        recorded_run_effect_findings(&EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBES)
    );
}

const DOCKER_IMAGE_REFERENCE_PROBES_DIRECTORY: &str = "2026-12-09-docker-image-reference";

const DOCKER_IMAGE_REFERENCE_PROBES: [GithubRunEffectProbe; 3] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control.yml",
        github_run_id: 48326236496,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-empty-tag.yml",
        github_run_id: 48326236515,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(Severity::Error, "uses-reference/empty-docker-image-tag")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-percent-in-image-name.yml",
        github_run_id: 48326236505,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "uses-reference/character-not-allowed-in-docker-image",
        )],
    },
];

#[test]
fn the_pipeline_reports_the_docker_images_that_failed_the_job_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(DOCKER_IMAGE_REFERENCE_PROBES_DIRECTORY),
        recorded_run_effect_findings(&DOCKER_IMAGE_REFERENCE_PROBES)
    );
}

const CACHE_MODE_OPERATIONS_PROBES_DIRECTORY: &str = "2026-12-09-cache-mode-operations";

const CACHE_MODE_OPERATIONS_PROBES: [GithubRunEffectProbe; 7] = [
    GithubRunEffectProbe {
        workflow_file: "probe-cache-save-without-cache-mode.yml",
        github_run_id: 48326279506,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cache-save-under-read-cache-mode.yml",
        github_run_id: 48326279161,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cache-restore-under-write-only-cache-mode.yml",
        github_run_id: 48326279487,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-cache-under-none-cache-mode.yml",
        github_run_id: 48326279226,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-caller-read-cache-mode-calls-a-saving-workflow.yml",
        github_run_id: 48326279522,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml",
        github_run_id: 48326279366,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(
            Severity::Error,
            "workflow-call/called-workflow-requests-more-cache-access",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml",
        github_run_id: 48326279348,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[],
    },
];

#[test]
fn the_pipeline_reports_the_cache_modes_github_measured() {
    let mut reported =
        run_effect_findings_of_probe_directory(CACHE_MODE_OPERATIONS_PROBES_DIRECTORY);
    let called_workflows: Vec<(String, Vec<(Severity, String)>)> = reported
        .extract_if(.., |file, _| file.starts_with("reusable-"))
        .collect();
    assert_eq!(
        reported,
        recorded_run_effect_findings(&CACHE_MODE_OPERATIONS_PROBES)
    );
    assert_eq!(
        called_workflows,
        [
            (
                "reusable-cache-save-without-cache-mode.yml".to_owned(),
                vec![(
                    Severity::Warning,
                    "cache-operation/cache-operation-blocked-by-cache-mode".to_owned()
                )]
            ),
            (
                "reusable-calling-a-write-cache-mode-job.yml".to_owned(),
                vec![(
                    Severity::Error,
                    "workflow-call/called-workflow-requests-more-cache-access".to_owned()
                )]
            ),
            ("reusable-write-cache-mode-job.yml".to_owned(), Vec::new()),
        ]
    );
}

const INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-repeating-a-literal-key-where-the-value-is-any";

const INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-matrix-insert-a-new-axis.yml",
        github_run_id: 48331007198,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-matrix-insert-repeating-an-axis.yml",
        github_run_id: 48331007202,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-strategy-insert-max-parallel.yml",
        github_run_id: 48331006818,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-strategy-insert-repeating-fail-fast.yml",
        github_run_id: 48331007052,
        outcome: GithubProbeOutcome::RunFailedAtStartup,
        findings: &[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")],
    },
];

#[test]
fn the_pipeline_reports_the_inserted_keys_that_failed_the_run_at_startup_on_github() {
    assert_eq!(
        run_effect_findings_of_probe_directory(
            INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBES_DIRECTORY
        ),
        recorded_run_effect_findings(&INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBES)
    );
}

const UNRESOLVABLE_REPOSITORY_REFERENCE_PROBES_DIRECTORY: &str =
    "2026-12-09-unresolvable-repository-references";

const UNRESOLVABLE_REPOSITORY_REFERENCE_PROBES: [GithubRunEffectProbe; 6] = [
    GithubRunEffectProbe {
        workflow_file: "probe-step-uses-builtin-name-with-ref.yml",
        github_run_id: 48312792227,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-step-uses-builtin-name.yml",
        github_run_id: 48312788730,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/invalid-uses-reference")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-step-uses-path-leaving-the-repository.yml",
        github_run_id: 48312792283,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-uses-colon-in-repository-path.yml",
        github_run_id: 48312792220,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-uses-dot-segment-in-repository-path.yml",
        github_run_id: 48312792372,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-uses-whitespace-in-git-ref.yml",
        github_run_id: 48312792196,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )],
    },
];

#[test]
fn the_pipeline_reports_the_references_github_could_not_resolve() {
    assert_eq!(
        run_effect_findings_of_probe_directory(UNRESOLVABLE_REPOSITORY_REFERENCE_PROBES_DIRECTORY),
        recorded_run_effect_findings(&UNRESOLVABLE_REPOSITORY_REFERENCE_PROBES)
    );
}

const SYMBOLIC_LINK_PROBES: [GithubRunEffectProbe; 2] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control.yml",
        github_run_id: 48313705999,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-symbolic-link.yml",
        github_run_id: 48313702754,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "symbolic-link-workflow/workflow-file-is-symbolic-link",
        )],
    },
];

struct SymbolicLinkProbeRepository;

impl GitRepository for SymbolicLinkProbeRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        let listed = |path: &str, mode: GitFileMode| GitListedFile {
            path: path.to_owned(),
            recorded_mode: GitRecordedMode::Tracked(mode),
        };
        Ok(GitWorkingTreeListing::Listed(vec![
            listed(
                ".github/workflows/probe-control.yml",
                GitFileMode::RegularFile,
            ),
            listed(
                ".github/workflows/probe-symbolic-link.yml",
                GitFileMode::SymbolicLink,
            ),
            listed(
                "workflow-sources/target-of-the-symbolic-link.yml",
                GitFileMode::RegularFile,
            ),
        ]))
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    }
}

#[test]
fn the_pipeline_reports_the_symbolic_link_github_rejected_in_the_workflows_directory() {
    let control = include_str!(
        "../probes/github/2026-12-09-symbolic-link-in-the-workflows-directory/probe-control.yml"
    );
    let target = include_str!(
        "../probes/github/2026-12-09-symbolic-link-in-the-workflows-directory/target-of-the-symbolic-link.yml"
    );
    let file_system = InMemoryFileSystem::new()
        .with_file("repository/.github/workflows/probe-control.yml", control)
        .with_file(
            "repository/.github/workflows/probe-symbolic-link.yml",
            target,
        )
        .with_file(
            "repository/workflow-sources/target-of-the-symbolic-link.yml",
            target,
        );
    let checked = check_paths(
        &file_system,
        &SymbolicLinkProbeRepository,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from("repository")],
    )
    .unwrap();
    let mut reported: BTreeMap<String, Vec<(Severity, String)>> = SYMBOLIC_LINK_PROBES
        .iter()
        .map(|probe| (probe.workflow_file.to_owned(), Vec::new()))
        .collect();
    for checked in &checked {
        for diagnostic in &checked.analysis.diagnostics {
            let file = checked
                .project
                .source(diagnostic.origin().source)
                .and_then(|source| source.name().strip_prefix("repository/.github/workflows/"))
                .unwrap()
                .to_owned();
            reported.entry(file).or_default().push((
                diagnostic.severity(),
                format!("{}/{}", diagnostic.rule(), diagnostic.code()),
            ));
        }
    }
    let expected: BTreeMap<String, Vec<(Severity, String)>> = SYMBOLIC_LINK_PROBES
        .iter()
        .map(|probe| {
            (
                probe.workflow_file.to_owned(),
                probe
                    .findings
                    .iter()
                    .map(|(severity, code)| (*severity, (*code).to_owned()))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(reported, expected);
}

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES_DIRECTORY: &str =
    "2026-12-09-action-manifest-nesting-depth-under-an-unknown-key";

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-key-nested-6-levels.yml",
        github_run_id: 48324322895,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-key-nested-99-levels.yml",
        github_run_id: 48324322780,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-key-nested-100-levels.yml",
        github_run_id: 48324322961,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-unknown-key-nested-101-levels.yml",
        github_run_id: 48324323085,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[
            (Severity::Error, "syntax-check/template-limit-exceeded"),
            (Severity::Warning, "syntax-check/ignored-unknown-key"),
        ],
    },
];

const ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES_DIRECTORY: &str =
    "2026-12-09-action-manifest-nesting-depth";

const ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-action-manifest-nested-6-levels.yml",
        github_run_id: 48323976074,
        outcome: GithubProbeOutcome::StepFailed,
        findings: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
    },
    GithubRunEffectProbe {
        workflow_file: "probe-action-manifest-nested-99-levels.yml",
        github_run_id: 48323975987,
        outcome: GithubProbeOutcome::StepFailed,
        findings: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
    },
    GithubRunEffectProbe {
        workflow_file: "probe-action-manifest-nested-100-levels.yml",
        github_run_id: 48323975955,
        outcome: GithubProbeOutcome::StepFailed,
        findings: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
    },
    GithubRunEffectProbe {
        workflow_file: "probe-action-manifest-nested-101-levels.yml",
        github_run_id: 48323976711,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected-in-action-manifest",
            ),
            (Severity::Error, "syntax-check/template-limit-exceeded"),
        ],
    },
];

const INSERTED_MAPPING_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] = &[(
    Severity::Error,
    "syntax-check/inserted-collection-not-expected-in-action-manifest",
)];

fn findings_of_probe_workflows_and_their_actions(
    directory: &str,
    probes: &[GithubRunEffectProbe],
) -> BTreeMap<String, Vec<(Severity, String)>> {
    let repository = "probe-directory-repository";
    let mut files = Vec::new();
    probe_files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("probes/github")
            .join(directory),
        ".github/workflows/",
        &mut files,
    );
    let file_system = files
        .iter()
        .fold(InMemoryFileSystem::new(), |file_system, (path, text)| {
            file_system.with_file(&format!("{repository}/{path}"), text.as_str())
        });
    let git = EveryFileTrackedWithoutExecutableBit {
        paths: files.iter().map(|(path, _)| path.clone()).collect(),
    };
    let checked = check_paths(
        &file_system,
        &git,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from(repository)],
    )
    .unwrap();
    let manifest_of = |workflow_file: &str| {
        format!(
            "{repository}/.github/workflows/{}-action/action.yml",
            workflow_file.trim_end_matches(".yml")
        )
    };
    let mut reported: BTreeMap<String, Vec<(Severity, String)>> = probes
        .iter()
        .map(|probe| (probe.workflow_file.to_owned(), Vec::new()))
        .collect();
    for checked in &checked {
        for diagnostic in &checked.analysis.diagnostics {
            let source = checked.project.source(diagnostic.origin().source).unwrap();
            let Some(probe) = probes.iter().find(|probe| {
                manifest_of(probe.workflow_file) == source.name()
                    || format!("{repository}/.github/workflows/{}", probe.workflow_file)
                        == source.name()
            }) else {
                continue;
            };
            reported
                .entry(probe.workflow_file.to_owned())
                .or_default()
                .push((
                    diagnostic.severity(),
                    format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                ));
        }
    }
    for findings in reported.values_mut() {
        findings.sort();
    }
    reported
}

fn probes_whose_failure_the_pipeline_misses(
    probes: &[GithubRunEffectProbe],
) -> BTreeSet<(&'static str, u64)> {
    probes
        .iter()
        .filter(|probe| {
            let reports_an_error = probe
                .findings
                .iter()
                .any(|(severity, _)| *severity == Severity::Error);
            let failed = matches!(
                probe.outcome,
                GithubProbeOutcome::StepFailed | GithubProbeOutcome::WorkflowFileRejectedAtLoad
            );
            failed != reports_an_error
        })
        .map(|probe| (probe.workflow_file, probe.github_run_id))
        .collect()
}

#[test]
fn the_pipeline_fails_an_action_manifest_past_one_hundred_levels_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES_DIRECTORY,
            &ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES
        ),
        recorded_run_effect_findings(&ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(
            &ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBES
        ),
        BTreeSet::new()
    );
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES_DIRECTORY,
            &ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES
        ),
        recorded_run_effect_findings(&ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(
            &ACTION_MANIFEST_NESTING_DEPTH_WITH_INSERTS_PROBES
        ),
        BTreeSet::new()
    );
}

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-with-a-mapping-value-in-env";

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-in-action-step-env.yml",
        github_run_id: 48326967661,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-action-step-with.yml",
        github_run_id: 48326967721,
        outcome: GithubProbeOutcome::StepFailed,
        findings: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-job-env.yml",
        github_run_id: 48326959648,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-workflow-step-env.yml",
        github_run_id: 48326963030,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )],
    },
];

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_a_mapping_of_strings_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES_DIRECTORY,
            &INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES
        ),
        recorded_run_effect_findings(&INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(&INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBES),
        BTreeSet::new()
    );
}

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-with-a-mapping-value-in-container-env";

const CONTAINER_ACTION_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Error,
    "container-action-runner/container-action-on-runner-without-docker-daemon",
);

const CONTAINER_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Warning,
    "container-runner/container-on-runner-without-docker-daemon",
);

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES: [GithubRunEffectProbe; 5] = [
    GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-in-container-action-env.yml",
        github_run_id: 48330753229,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[CONTAINER_ACTION_ON_UBUNTU_SLIM],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-in-job-container-env.yml",
        github_run_id: 48330753680,
        outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
        findings: &[CONTAINER_ON_UBUNTU_SLIM],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-container-action-env.yml",
        github_run_id: 48330753408,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[
            CONTAINER_ACTION_ON_UBUNTU_SLIM,
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected-in-action-manifest",
            ),
        ],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-job-container-env.yml",
        github_run_id: 48330744547,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-service-env.yml",
        github_run_id: 48330748685,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ],
    },
];

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_a_container_env_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES_DIRECTORY,
            &INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES
        ),
        recorded_run_effect_findings(&INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(
            &INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBES
        ),
        BTreeSet::new()
    );
}

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-with-a-mapping-value-in-workflow-env-and-step-with";

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-in-workflow-env.yml",
        github_run_id: 48333675181,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-in-workflow-step-with.yml",
        github_run_id: 48333675223,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-workflow-env.yml",
        github_run_id: 48333671664,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-mapping-in-workflow-step-with.yml",
        github_run_id: 48333668132,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )],
    },
];

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_the_workflow_env_and_a_step_with_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES_DIRECTORY,
            &INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES
        ),
        recorded_run_effect_findings(
            &INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES
        )
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(
            &INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBES
        ),
        BTreeSet::new()
    );
}

const INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-expression-under-call-with";

const INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES: [GithubRunEffectProbe; 1] =
    [GithubRunEffectProbe {
        workflow_file: "probe-insert-expression-under-call-with.yml",
        github_run_id: 48335243017,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/expression-not-allowed")],
    }];

#[test]
fn the_pipeline_rejects_an_expression_under_insert_in_the_with_of_a_call_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES_DIRECTORY,
            &INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES
        ),
        recorded_run_effect_findings(&INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(&INSERT_EXPRESSION_UNDER_CALL_WITH_PROBES),
        BTreeSet::new()
    );
}

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-with-a-sequence-value-in-env";

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES: [GithubRunEffectProbe; 4] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control-insert-expression-in-action-step-env.yml",
        github_run_id: 48334686414,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-control-insert-expression-in-workflow-step-env.yml",
        github_run_id: 48334686527,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-sequence-in-action-step-env.yml",
        github_run_id: 48334686377,
        outcome: GithubProbeOutcome::StepFailed,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected-in-action-manifest",
        )],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-sequence-in-workflow-step-env.yml",
        github_run_id: 48334683746,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )],
    },
];

#[test]
fn the_pipeline_fails_a_sequence_under_insert_in_a_step_env_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES_DIRECTORY,
            &INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES
        ),
        recorded_run_effect_findings(&INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES)
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(&INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBES),
        BTreeSet::new()
    );
}

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES_DIRECTORY: &str =
    "2026-12-09-insert-repeating-a-literal-key-where-a-mapping-is-allowed";

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES: [GithubRunEffectProbe; 2] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control-insert-a-new-with-key.yml",
        github_run_id: 48330164755,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/expression-not-allowed")],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-insert-repeating-a-literal-with-key.yml",
        github_run_id: 48330161331,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        findings: &[(Severity::Error, "syntax-check/expression-not-allowed")],
    },
];

#[test]
fn the_pipeline_rejects_insert_under_the_with_of_a_reusable_workflow_call_as_github_did() {
    assert_eq!(
        findings_of_probe_workflows_and_their_actions(
            INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES_DIRECTORY,
            &INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES
        ),
        recorded_run_effect_findings(
            &INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES
        )
    );
    assert_eq!(
        probes_whose_failure_the_pipeline_misses(
            &INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBES
        ),
        BTreeSet::new()
    );
}

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBES_DIRECTORY: &str =
    "2026-12-09-workflow-name-from-a-literal-expression";

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBES: [GithubRunEffectProbe; 2] = [
    GithubRunEffectProbe {
        workflow_file: "probe-control.yml",
        github_run_id: 48326958169,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
    GithubRunEffectProbe {
        workflow_file: "probe-workflow-name-from-a-literal-expression.yml",
        github_run_id: 48326958374,
        outcome: GithubProbeOutcome::WorkflowRan,
        findings: &[],
    },
];

#[test]
fn the_pipeline_loads_a_workflow_named_by_a_literal_expression_as_github_did() {
    assert_eq!(
        run_effect_findings_of_probe_directory(
            WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBES_DIRECTORY
        ),
        recorded_run_effect_findings(&WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBES)
    );
}
