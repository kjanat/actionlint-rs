use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};

fn workflow_and_composite(
    workflow_step: &str,
    composite_step: &str,
    rule: &str,
) -> Vec<crate::common::Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n{workflow_step}"
        ),
    );
    fixture.manifest(
        "action.yml",
        &format!("name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n{composite_step}"),
    );
    findings(&fixture.build(), rule)
}

fn single_run(script: &str) -> Vec<String> {
    let text = format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: {}\n",
        serde_like_quote(script)
    );
    workflow_findings(&text, "deprecated-commands")
        .into_iter()
        .map(|finding| finding.text)
        .collect()
}

fn serde_like_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[test]
fn deprecated_commands_reports_job_steps_and_composite_steps() {
    let findings = workflow_and_composite(
        "      - run: echo \"::set-output name=result::42\"\n",
        "    - run: |\n        echo \"::add-path::/opt/bin\"\n      shell: bash\n",
        "deprecated-commands",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "deprecated-workflow-command", "set-output"),
            ("action.yml", "deprecated-workflow-command", "add-path"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "workflow command \"set-output\" is disabled on GitHub Actions; write `echo \"{name}={value}\" >> \"$GITHUB_OUTPUT\"` instead"
    );
}

#[test]
fn deprecated_commands_follow_the_go_scanner_cases() {
    let cases: [(&str, &[&str]); 15] = [
        ("::save-state name=foo::42", &["save-state"]),
        ("::set-output name=foo::42", &["set-output"]),
        ("::set-env name=foo::42", &["set-env"]),
        ("::add-path::/path/to/foo", &["add-path"]),
        ("hello::set-output name=foo::42 world", &["set-output"]),
        (
            "::set-output name=foo::42 ::set-output name=bar::xxx",
            &["set-output", "set-output"],
        ),
        (
            "::set-output name=foo::42 ::add-path::/path/to/foo ::save-state name=foo::42",
            &["set-output", "add-path", "save-state"],
        ),
        (
            "hello::set-output name=foo::42 how ::add-path::/path/to/foo are ::save-state name=foo::42 you",
            &["set-output", "add-path", "save-state"],
        ),
        ("::set-output hello name=foo::42", &[]),
        ("::set-output    \t\t    name=foo::42", &["set-output"]),
        ("", &[]),
        ("echo 'do not use set-output!'", &[]),
        ("::save-state name=foo_bar-woo::42", &["save-state"]),
        ("::save-state name=-foo::42", &[]),
        ("::save-state myname=foo::42", &[]),
    ];
    for (script, expected) in cases {
        assert_eq!(single_run(script), expected, "{script}");
    }
}

#[test]
fn empty_run_reports_job_steps_and_composite_steps() {
    let findings = workflow_and_composite(
        "      - run:\n      - run: ''\n      - run: echo\n",
        "    - run: ' '\n      shell: bash\n",
        "empty-run",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "empty-run-script", "run:"),
            ("workflow.yml", "empty-run-script", "''"),
            ("action.yml", "empty-run-script", "' '"),
        ]
    );
}

#[test]
fn env_var_reports_every_environment_block() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\nenv:\n  BAD NAME: x\njobs:\n  test:\n    runs-on: ubuntu-latest\n    env:\n      A=B: x\n    container:\n      image: alpine\n      env:\n        'C&D': x\n    services:\n      cache:\n        image: redis\n        env:\n          \"E\\tF\": x\n    steps:\n      - run: echo\n        env:\n          GOOD_NAME: x\n          'G H': x\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: bash\n      env:\n        'I J': x\n",
    );
    fixture.manifest(
        "container/action.yml",
        "name: n\ndescription: d\nruns:\n  using: docker\n  image: Dockerfile\n  env:\n    'K=L': x\n",
    );
    let findings = findings(&fixture.build(), "env-var");
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "invalid-environment-variable-name",
                "BAD NAME"
            ),
            ("workflow.yml", "invalid-environment-variable-name", "A=B"),
            ("workflow.yml", "invalid-environment-variable-name", "'C&D'"),
            (
                "workflow.yml",
                "invalid-environment-variable-name",
                "\"E\\tF\""
            ),
            ("workflow.yml", "invalid-environment-variable-name", "'G H'"),
            ("action.yml", "invalid-environment-variable-name", "'I J'"),
            (
                "container/action.yml",
                "invalid-environment-variable-name",
                "'K=L'"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "environment variable name \"BAD NAME\" contains U+0020; a name cannot contain \"&\", \"=\", U+0020 or U+0009"
    );
}

#[test]
fn empty_job_reports_jobs_without_steps() {
    let findings = workflow_findings(
        "on: push\njobs:\n  empty:\n    runs-on: ubuntu-latest\n    steps: []\n  call:\n    uses: ./.github/workflows/called.yml\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
        "empty-job",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "job-without-steps", "empty")]
    );
    assert_eq!(
        findings[0].message,
        "job \"empty\" has no steps and calls no reusable workflow, and GitHub Actions rejects such a job"
    );
}

#[test]
fn empty_triggers_reports_an_on_section_without_events() {
    let findings = workflow_findings(
        "on: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
        "empty-triggers",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "workflow-without-triggers", "{}")]
    );
}

#[test]
fn empty_defaults_reports_workflow_and_job_defaults() {
    let findings = workflow_findings(
        "on: push\ndefaults:\n  run: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults: {}\n    steps:\n      - run: echo\n  other:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell: bash\n    steps:\n      - run: echo\n",
        "empty-defaults",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "defaults-without-setting", "run: {}"),
            ("workflow.yml", "defaults-without-setting", "{}"),
        ]
    );
}

#[test]
fn cache_write_untrusted_reports_workflow_and_job_cache_modes() {
    let findings = workflow_findings(
        "on: [push, pull_request_target, issue_comment]\ncache-mode: write\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n  writer:\n    runs-on: ubuntu-latest\n    cache-mode: write-only\n    steps:\n      - run: echo\n  guarded:\n    if: github.event_name == 'push'\n    runs-on: ubuntu-latest\n    cache-mode: write\n    steps:\n      - run: echo\n",
        "cache-write-untrusted",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "cache-writes-on-low-trust-trigger", "write"),
            (
                "workflow.yml",
                "cache-writes-on-low-trust-trigger",
                "write-only"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "cache-mode grants cache writes, and the low-trust \"issue_comment\", \"pull_request_target\" events start this workflow; untrusted input can poison caches that privileged workflows restore, so use read or none"
    );
    assert_eq!(
        workflow_findings(
            "on: [push, pull_request]\ncache-mode: write\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
            "cache-write-untrusted"
        ),
        []
    );
}

#[test]
fn action_manifest_rules_report_manifest_parts() {
    let manifest = "name: n\ndescriptio: d\nauthr: a\nruns:\n  using: node20\n  main: index.js\ninputs:\n  token:\n    description: t\n    deprecationMessage: ''\n  1st:\n    description: x\noutputs:\n  'out put':\n    description: o\nbranding:\n  icon: rocket\n  color: blue\n";
    let collect = |rule| {
        manifest_findings(manifest, rule)
            .into_iter()
            .map(|finding| (finding.code, finding.text))
            .collect::<Vec<_>>()
    };
    let owned = |code: &str, text: &str| vec![(code.to_owned(), text.to_owned())];
    assert_eq!(
        collect("action-branding"),
        owned("unknown-branding-icon", "rocket")
    );
    assert_eq!(
        collect("action-input-deprecation"),
        owned("empty-deprecation-message", "''")
    );
    assert_eq!(
        collect("action-input-id"),
        owned("invalid-action-input-id", "1st")
    );
    assert_eq!(
        collect("action-output-id"),
        owned("invalid-action-output-id", "'out put'")
    );
    assert_eq!(
        collect("action-runtime"),
        owned("runtime-replaced-by-node24", "node20")
    );
    assert_eq!(
        collect("misspelled-action-metadata-key"),
        vec![
            (
                "key-one-edit-from-documented-key".to_owned(),
                "descriptio".to_owned()
            ),
            (
                "key-one-edit-from-documented-key".to_owned(),
                "authr".to_owned()
            ),
        ]
    );
    let runtime = manifest_findings(manifest, "action-runtime");
    assert_eq!(
        runtime[0].message,
        "runs.using \"node20\" is no longer a runner runtime, and the runner runs the action with node24; set runs.using to node24"
    );
    let misspelled = manifest_findings(manifest, "misspelled-action-metadata-key");
    assert_eq!(
        misspelled[0].message,
        "key \"descriptio\" is one edit away from \"description\", which the manifest lacks, and GitHub Actions ignores \"descriptio\"; rename it to \"description\""
    );
}

#[test]
fn composite_action_output_value_ports_go_composite_output_requires_value() {
    let cases: [(&str, &str, Option<&str>); 9] = [
        (
            "{probe: {description: test}}",
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            "\n  probe: {}\n",
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            "{probe: {description: test, value: ok}}",
            "{using: composite, steps: []}",
            None,
        ),
        // Go accepts "VALUE", and the runner looks up properties by ordinal comparison at upstream/actions-runner src/Sdk/WorkflowParser/ObjectTemplating/Schema/MappingDefinition.cs:72.
        (
            "{probe: {VALUE: ok}}",
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            "{probe: {value: {a: b}}}",
            "{using: composite, steps: []}",
            None,
        ),
        ("{probe: test}", "{using: composite, steps: []}", None),
        ("{}", "{using: composite, steps: []}", None),
        (
            "{probe: {description: test}}",
            "{using: node24, main: main.js}",
            None,
        ),
        (
            "{probe: {description: test}}",
            "{using: docker, image: docker://alpine}",
            None,
        ),
    ];
    for (outputs, runs, expected) in cases {
        let manifest =
            format!("name: Probe\ndescription: Audit\noutputs: {outputs}\nruns: {runs}\n");
        let findings = manifest_findings(&manifest, "composite-action-output-value");
        let found = findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>();
        let wanted = expected
            .map(|text| ("composite-output-without-value", text))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(found, wanted, "{outputs} {runs}");
    }
    let findings = manifest_findings(
        "name: Probe\ndescription: Audit\noutputs: {probe: {description: test}}\nruns: {using: composite, steps: []}\n",
        "composite-action-output-value",
    );
    assert_eq!(
        findings[0].message,
        "composite action output \"probe\" lacks a \"value\" key, and the runner leaves the output empty; add a \"value\" key with the expression that produces it"
    );
}

#[test]
fn action_manifest_rules_accept_current_manifests() {
    let manifest = "name: n\ndescription: d\nauthor: a\nextension-key: x\nruns:\n  using: node24\n  main: index.js\ninputs:\n  token:\n    description: t\n    deprecationMessage: use the app token\noutputs:\n  result:\n    description: r\nbranding:\n  icon: Git-Branch\n  color: blue\n";
    for rule in [
        "action-branding",
        "action-input-deprecation",
        "action-input-id",
        "action-output-id",
        "action-runtime",
        "misspelled-action-metadata-key",
    ] {
        assert_eq!(manifest_findings(manifest, rule), [], "{rule}");
    }
}
