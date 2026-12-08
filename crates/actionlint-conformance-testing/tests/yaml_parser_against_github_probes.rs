use actionlint_diagnostic::Severity;
use actionlint_source_text::{SourceId, SourceText};
use actionlint_yaml_syntax::{Node, parse_yaml};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubVerdict {
    RanTheJob,
    RejectedTheWorkflowFile,
}

struct GithubProbe {
    file_name: &'static str,
    workflow_text: &'static str,
    github_run_id: u64,
    verdict: GithubVerdict,
}

const RUNNER_VERSION_OF_THE_PROBE_RUNS: &str = "2.338.2";

const PROBES_FROM_2026_12_08: [GithubProbe; 4] = [
    GithubProbe {
        file_name: "probe-flow-sequence-unquoted-expression.yml",
        workflow_text: include_str!(
            "../probes/github/2026-12-08-yaml-expression-syntax/probe-flow-sequence-unquoted-expression.yml"
        ),
        github_run_id: 47998208936,
        verdict: GithubVerdict::RejectedTheWorkflowFile,
    },
    GithubProbe {
        file_name: "probe-flow-sequence-quoted-expression.yml",
        workflow_text: include_str!(
            "../probes/github/2026-12-08-yaml-expression-syntax/probe-flow-sequence-quoted-expression.yml"
        ),
        github_run_id: 47998212886,
        verdict: GithubVerdict::RanTheJob,
    },
    GithubProbe {
        file_name: "probe-plain-scalar-colon-space-in-expression-string.yml",
        workflow_text: include_str!(
            "../probes/github/2026-12-08-yaml-expression-syntax/probe-plain-scalar-colon-space-in-expression-string.yml"
        ),
        github_run_id: 47998210709,
        verdict: GithubVerdict::RejectedTheWorkflowFile,
    },
    GithubProbe {
        file_name: "probe-repeated-insert-key.yml",
        workflow_text: include_str!(
            "../probes/github/2026-12-08-yaml-expression-syntax/probe-repeated-insert-key.yml"
        ),
        github_run_id: 47998212725,
        verdict: GithubVerdict::RanTheJob,
    },
];

macro_rules! yaml_service_parser_probe {
    ($file_name:literal, $github_run_id:literal, $verdict:ident) => {
        GithubProbe {
            file_name: $file_name,
            workflow_text: include_str!(concat!(
                "../probes/github/2026-12-08-yaml-service-parser/",
                $file_name
            )),
            github_run_id: $github_run_id,
            verdict: GithubVerdict::$verdict,
        }
    };
}

const YAML_SERVICE_PARSER_PROBES_FROM_2026_12_08: [GithubProbe; 15] = [
    yaml_service_parser_probe!(
        "probe-hash-directly-after-flow-sequence.yml",
        48019676923,
        RanTheJob
    ),
    yaml_service_parser_probe!(
        "probe-colon-space-in-flow-plain-scalar.yml",
        48019676829,
        RanTheJob
    ),
    yaml_service_parser_probe!("probe-bare-exclamation-tag.yml", 48019676893, RanTheJob),
    yaml_service_parser_probe!(
        "probe-flow-implicit-key-spanning-lines.yml",
        48019672422,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-question-mark-in-flow-plain-scalar.yml",
        48019674535,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-block-scalar-indentation-zero.yml",
        48019670677,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-yaml-version-1-2-directive.yml",
        48019668652,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-leading-document-end-marker.yml",
        48019664823,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-escaped-slash-in-double-quotes.yml",
        48019662883,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-anchor-name-with-dot.yml",
        48019660485,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-colon-at-flow-plain-scalar-start.yml",
        48019658362,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-unknown-directive.yml",
        48019653240,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-value-indicator-without-key.yml",
        48019656116,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-tab-before-comment-line.yml",
        48019651497,
        RejectedTheWorkflowFile
    ),
    yaml_service_parser_probe!(
        "probe-tab-after-sequence-dash.yml",
        48019649927,
        RejectedTheWorkflowFile
    ),
];

fn verdict_of_the_yaml_parser(probe: &GithubProbe) -> GithubVerdict {
    let source = SourceText::new(SourceId::new(0), probe.file_name, probe.workflow_text).unwrap();
    let parsed = parse_yaml(&source);
    let reports_an_error = parsed
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity() == Severity::Error);
    if reports_an_error {
        GithubVerdict::RejectedTheWorkflowFile
    } else {
        GithubVerdict::RanTheJob
    }
}

#[test]
fn the_yaml_parser_accepts_and_rejects_what_github_did() {
    for probe in PROBES_FROM_2026_12_08
        .iter()
        .chain(&YAML_SERVICE_PARSER_PROBES_FROM_2026_12_08)
    {
        assert_eq!(
            verdict_of_the_yaml_parser(probe),
            probe.verdict,
            "{} (GitHub run {}, runner {})",
            probe.file_name,
            probe.github_run_id,
            RUNNER_VERSION_OF_THE_PROBE_RUNS
        );
    }
}

fn value_of_key<'tree>(mapping: &'tree Node, key: &str) -> &'tree Node {
    let entries = &mapping.as_mapping().unwrap().entries;
    let entry = entries
        .iter()
        .find(|entry| {
            entry
                .key
                .as_scalar()
                .is_some_and(|scalar| scalar.value == key)
        })
        .unwrap();
    &entry.value
}

#[test]
fn the_repeated_insert_key_probe_keeps_both_entries() {
    let probe = &PROBES_FROM_2026_12_08[3];
    let source = SourceText::new(SourceId::new(0), probe.file_name, probe.workflow_text).unwrap();
    let parsed = parse_yaml(&source);
    assert!(parsed.diagnostics.is_empty());
    let stream = parsed.value.unwrap();
    let jobs = value_of_key(&stream.documents[0].root, "jobs");
    let environment = value_of_key(value_of_key(jobs, "probe"), "env");
    let entries = &environment.as_mapping().unwrap().entries;
    let keys_and_values: Vec<(&str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry.key.as_scalar().unwrap().value.as_str(),
                entry.value.as_scalar().unwrap().value.as_str(),
            )
        })
        .collect();
    assert_eq!(
        keys_and_values,
        [
            ("${{ insert }}", r#"${{ fromJSON('{"FIRST":"one"}') }}"#),
            ("${{ insert }}", r#"${{ fromJSON('{"SECOND":"two"}') }}"#),
        ]
    );
    assert_ne!(entries[0].key.span, entries[1].key.span);
}
