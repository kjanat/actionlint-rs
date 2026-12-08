use actionlint::diagnostic::Severity;
use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::WorkflowCall;
use actionlint_conformance_testing::reference_conformance::{
    CaseIdentifier, ComparisonContract, InputKind, ReferenceCase, ReferenceExpectation,
    RustVerdict, observe_rust_verdict,
};
use actionlint_project_model::{
    DocumentId, DocumentKind, DocumentRole, ProjectBuilder, UsesCaller, UsesResolution, UsesSiteId,
};
use actionlint_rule_api::RuleSet;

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
    let disagreements: Vec<String> = PROBES_FROM_2026_12_08
        .iter()
        .filter(|probe| load_verdict_of_the_pipeline(probe) != probe.verdict)
        .map(|probe| {
            format!(
                "{} (GitHub run {}: {:?})",
                probe.file_name, probe.github_run_id, probe.verdict
            )
        })
        .collect();
    assert_eq!(disagreements, Vec::<String>::new());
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
