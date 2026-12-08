use actionlint_conformance_testing::reference_conformance::{
    CaseIdentifier, ComparisonContract, InputKind, ReferenceCase, ReferenceExpectation,
    RustVerdict, observe_rust_verdict,
};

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

const PROBES_FROM_2026_12_08: [GithubProbe; 33] = [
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
