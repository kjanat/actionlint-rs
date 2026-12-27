use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::declarations::DeclaredCode;
use actionlint_linter::declarations::RuleDeclaration;
use actionlint_linter::enablement::RuleEnablement;
use actionlint_linter::enablement::RuleState;
use actionlint_linter::interface::RuleCode;
use actionlint_linter::legacy_names::LegacyRuleNames;
use actionlint_linter::suppression::PolicyOutcome;
use actionlint_linter::suppression::SuppressionPolicy;
use actionlint_linter::suppression::apply_policy;
use actionlint_semantic::Action;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::ProjectCallGraph;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSiteId;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::DocumentKind;
use actionlint_workflow::model::RepositoryReference;

use crate::file_on_github;

const FAILURE: RuleCode = RuleCode::new("sample-failure", Severity::Error)
    .github_rejects(GithubRejection::WhereGithubEvaluatesThePlace);

const LOAD_FAILURE: RuleCode = RuleCode::new("sample-load-failure", Severity::Error)
    .github_rejects(GithubRejection::WhenGithubLoadsTheFile);

const FAILURE_OF_THE_CALLED_FILE: RuleCode =
    RuleCode::new("called-file-fails-to-load", Severity::Error)
        .github_rejects(GithubRejection::WhenGithubLoadsTheFile);

const MISTAKE: RuleCode =
    RuleCode::new("sample-mistake", Severity::Warning).with_calling_line_severity(Severity::Error);

/// A file of the repository `octo/<name>` at `v1`.
#[derive(Clone, Copy)]
struct RemoteFile<'text> {
    uses: &'static str,
    repository: &'static str,
    path: &'static str,
    text: &'text str,
}

fn action<'text>(
    uses: &'static str,
    repository: &'static str,
    text: &'text str,
) -> RemoteFile<'text> {
    RemoteFile {
        uses,
        repository,
        path: "action.yml",
        text,
    }
}

fn project_calling(workflow: &str, files: &[RemoteFile<'_>]) -> Project {
    project_with_an_own_action(workflow, None, files)
}

/// The workflow calls the own action as `./tools/setup`.
fn project_with_an_own_action(
    workflow: &str,
    own_action: Option<&str>,
    files: &[RemoteFile<'_>],
) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let mut resolutions = Vec::new();
    if let Some(own_action) = own_action {
        let manifest = builder
            .add_document(
                "tools/setup/action.yml",
                own_action,
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "tools/setup".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        resolutions.push(("./tools/setup", UsesResolution::Action(action)));
    }
    for file in files {
        let is_a_manifest = file.path == "action.yml";
        let (kind, role) = if is_a_manifest {
            (
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
        } else {
            (
                DocumentKind::Workflow,
                DocumentRole::ReusableWorkflowReferencedByUses,
            )
        };
        let document = builder
            .add_remote_document(
                &file_on_github(&format!("octo/{}", file.repository), file.path, "v1"),
                file.text,
                kind,
                role,
            )
            .unwrap();
        let resolution = if is_a_manifest {
            let action = builder
                .add_action(Action {
                    identity: ActionIdentity::Repository(RepositoryReference {
                        host: ActionHost::DefaultHost,
                        owner: "octo".to_owned(),
                        repository: file.repository.to_owned(),
                        subpath: None,
                        git_ref: Some("v1".to_owned()),
                    }),
                    declaration: ActionDeclaration::ManifestFile { manifest: document },
                })
                .unwrap();
            UsesResolution::Action(action)
        } else {
            UsesResolution::ReusableWorkflow(document)
        };
        resolutions.push((file.uses, resolution));
    }
    for (uses, resolution) in resolutions {
        let sites: Vec<UsesSiteId> = builder
            .uses_sites()
            .into_iter()
            .filter(|site| site.specification.text.value == uses)
            .map(|site| site.id)
            .collect();
        for site in sites {
            builder.resolve_uses(site, resolution).unwrap();
        }
    }
    builder.build()
}

fn place_in(project: &Project, source: SourceId, text: &str) -> Location {
    let start = project.source(source).unwrap().text().find(text).unwrap();
    Location {
        source,
        span: Span::new(
            ByteOffset::from_usize(start).unwrap(),
            ByteOffset::from_usize(start + text.len()).unwrap(),
        )
        .unwrap(),
    }
}

fn place(project: &Project, repository: &str, text: &str) -> Location {
    let document = project
        .documents()
        .iter()
        .find(|document| {
            document
                .source()
                .name()
                .starts_with(&format!("github.com/octo/{repository}/"))
        })
        .unwrap();
    place_in(project, document.source().id(), text)
}

fn finding(project: &Project, code: &RuleCode, repository: &str, text: &str) -> Diagnostic {
    finding_at(project, code, place(project, repository, text), text)
}

fn finding_at(project: &Project, code: &RuleCode, origin: Location, text: &str) -> Diagnostic {
    let document = project
        .documents()
        .iter()
        .find(|document| document.source().id() == origin.source)
        .unwrap()
        .id();
    ProjectCallGraph::new(project)
        .calls_from_project_files_reaching(document)
        .into_iter()
        .fold(
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new(code.name).unwrap(),
                code.default_severity,
                origin,
                format!("{text} is wrong"),
            )
            .with_github_rejection(code.github_rejection),
            |finding, call| {
                finding.with_reported_through(Location {
                    source: call.document.source(),
                    span: call.span,
                })
            },
        )
}

fn policy_outcome(project: &Project, findings: Vec<Diagnostic>) -> PolicyOutcome {
    policy_with(project, findings, &SuppressionPolicy::default())
}

fn policy_with(
    project: &Project,
    findings: Vec<Diagnostic>,
    policy: &SuppressionPolicy,
) -> PolicyOutcome {
    let rule = RuleDeclaration::new(
        RuleId::new("sample-rule").unwrap(),
        "test rule",
        "DocumentFile",
        [FAILURE, LOAD_FAILURE, FAILURE_OF_THE_CALLED_FILE, MISTAKE]
            .iter()
            .map(|code| DeclaredCode::declaring(code).unwrap())
            .collect(),
        Vec::new(),
    )
    .unwrap();
    apply_policy(
        project,
        &[rule],
        LegacyRuleNames::default(),
        findings,
        &Completeness::complete(),
        policy,
    )
    .unwrap()
}

fn kept(project: &Project, findings: Vec<Diagnostic>) -> Vec<actionlint_linter::report::Finding> {
    let outcome = policy_outcome(project, findings);
    similar_asserts::assert_eq!(actual: outcome.hidden_remote_findings, expected: 0);
    outcome.diagnostics
}

fn texts(project: &Project, locations: &[Location]) -> Vec<String> {
    locations
        .iter()
        .map(|location| {
            let source = project.source(location.source).unwrap();
            source.slice(location.span).unwrap().to_owned()
        })
        .collect()
}

const ACTION_WITH_TWO_WRONG_SCRIPTS: &str =
    include_str!("findings_on_the_calling_line/action-with-two-wrong-scripts-action.yml");

#[test]
fn several_failures_of_one_code_in_an_action_are_one_finding_on_each_line_that_calls_it() {
    const CALL_BY_COMMIT: &str = "octo/pinned@0123456789abcdef0123456789abcdef01234567";
    let project = project_calling(
        include_str!("findings_on_the_calling_line/calls-by-tag-and-by-commit-workflow.yml"),
        &[
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
            action(CALL_BY_COMMIT, "pinned", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let found = kept(
        &project,
        ["setup", "pinned"]
            .into_iter()
            .flat_map(|repository| {
                ["first-script", "second-script"]
                    .map(|text| finding(&project, &FAILURE, repository, text))
            })
            .collect(),
    );
    let described: Vec<_> = found
        .iter()
        .map(|finding| {
            (
                texts(&project, &[finding.origin()]),
                finding.message(),
                finding.cause().unwrap(),
                finding.help().unwrap(),
                texts(&project, finding.found_inside()),
                finding.fails_check(),
            )
        })
        .collect();
    let places = || vec!["first-script".to_owned(), "second-script".to_owned()];
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (
                vec!["octo/setup@v1".to_owned()],
                "action \"octo/setup@v1\" fails the run",
                "first-script is wrong",
                "use another version, or report it at https://github.com/octo/setup/issues",
                places(),
                true,
            ),
            (
                vec![CALL_BY_COMMIT.to_owned()],
                "action \"octo/pinned\" fails the run",
                "first-script is wrong",
                "use another version, or report it at https://github.com/octo/pinned/issues",
                places(),
                true,
            ),
        ]
    );
}

const ACTION_WITH_STEPS_FOR_ONE_INPUT_AND_FOR_ONE_SYSTEM: &str = include_str!(
    "findings_on_the_calling_line/action-with-steps-for-one-input-and-for-one-system-action.yml"
);

/// Each entry is what a finding in the step for one input, and one in the step for one runner,
/// becomes: the consequence it states, its severity, whether it fails the check, and whether other inputs
/// help.
#[test]
fn a_failure_behind_a_condition_exists_only_for_the_calls_that_can_reach_it() {
    let outcomes_of = |runner: &str, inputs: &str| {
        let project = project_calling(
            &include_str!("findings_on_the_calling_line/call-with-inputs-on-a-runner-workflow.yml")
                .replace("RUNNER", runner)
                .replace("INPUTS", inputs),
            &[action(
                "octo/setup@v1",
                "setup",
                ACTION_WITH_STEPS_FOR_ONE_INPUT_AND_FOR_ONE_SYSTEM,
            )],
        );
        ["script-of-the-full-mode", "script-for-windows"].map(|text| {
            kept(&project, vec![finding(&project, &FAILURE, "setup", text)])
                .first()
                .map(|finding| {
                    let consequence = finding
                        .message()
                        .trim_start_matches("action \"octo/setup@v1\" ")
                        .to_owned();
                    (
                        consequence,
                        finding.severity(),
                        finding.fails_check(),
                        finding
                            .help()
                            .unwrap()
                            .starts_with("give it other inputs, "),
                    )
                })
        })
    };
    let can_fail = || {
        Some((
            "can fail the run".to_owned(),
            Severity::Information,
            false,
            false,
        ))
    };
    similar_asserts::assert_eq!(
        actual: [
            outcomes_of("ubuntu-latest", "{}"),
            outcomes_of("ubuntu-latest", "{ mode: full }"),
            outcomes_of("windows-latest", "{ mode: \"${{ github.ref_name }}\" }"),
            outcomes_of("\"${{ vars.RUNNER }}\"", "{ MODE: quick }"),
        ],
        expected: [
            [None, None],
            [
                Some((
                    "fails the run".to_owned(),
                    Severity::Error,
                    true,
                    true,
                )),
                None,
            ],
            [can_fail(), can_fail()],
            [None, can_fail()],
        ]
    );
}

/// Other inputs stop the first failure and leave the second.
#[test]
fn a_failure_with_every_input_comes_before_one_that_the_inputs_of_the_call_turn_on() {
    const STEP_FOR_ONE_INPUT: &str = "{ if: inputs.mode == 'full', run: for-one-input }";
    const STEP_WITHOUT_A_CONDITION: &str = "{ run: with-every-input }";
    let described = |first_step: &str, second_step: &str| {
        let project = project_calling(
            include_str!("findings_on_the_calling_line/call-in-the-full-mode-workflow.yml"),
            &[action(
                "octo/setup@v1",
                "setup",
                &include_str!("findings_on_the_calling_line/action-with-two-steps-action.yml")
                    .replace("FIRST_STEP", first_step)
                    .replace("SECOND_STEP", second_step),
            )],
        );
        let mut origins = ["for-one-input", "with-every-input"]
            .map(|text| (place(&project, "setup", text), text));
        origins.sort_by_key(|(origin, _)| origin.span.start());
        let findings = origins
            .map(|(origin, text)| finding_at(&project, &FAILURE, origin, text))
            .to_vec();
        kept(&project, findings)
            .iter()
            .map(|finding| {
                (
                    finding.cause().unwrap().to_owned(),
                    finding.help().unwrap().to_owned(),
                    texts(&project, finding.found_inside()),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = [(
        "with-every-input is wrong".to_owned(),
        "use another version, or report it at https://github.com/octo/setup/issues".to_owned(),
        vec!["with-every-input".to_owned(), "for-one-input".to_owned()],
    )];
    similar_asserts::assert_eq!(
        actual: [
            described(STEP_FOR_ONE_INPUT, STEP_WITHOUT_A_CONDITION),
            described(STEP_WITHOUT_A_CONDITION, STEP_FOR_ONE_INPUT),
        ],
        expected: [expected.clone().to_vec(), expected.to_vec()]
    );
}

const ACTION_WITH_A_TOLERATED_STEP: &str =
    include_str!("findings_on_the_calling_line/action-with-a-tolerated-step-action.yml");

/// The third call reaches a tolerated failure and one that depends on the run, and the finding is
/// about the second.
#[test]
fn a_failure_that_continue_on_error_tolerates_never_says_that_the_run_can_fail() {
    let statement = |step_keys: &str, texts_of_the_findings: &[&str]| {
        let project = project_calling(
            &include_str!(
                "findings_on_the_calling_line/call-in-a-step-with-other-keys-workflow.yml"
            )
            .replace("STEP_KEYS:", step_keys),
            &[action(
                "octo/setup@v1",
                "setup",
                ACTION_WITH_A_TOLERATED_STEP,
            )],
        );
        let findings = texts_of_the_findings
            .iter()
            .map(|text| finding(&project, &FAILURE, "setup", text))
            .collect();
        kept(&project, findings)
            .iter()
            .map(|finding| {
                (
                    finding.message().to_owned(),
                    finding.cause().unwrap().to_owned(),
                    finding.severity(),
                    finding.fails_check(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = |consequence: &str, cause: &str| {
        vec![(
            format!("action \"octo/setup@v1\" {consequence}"),
            cause.to_owned(),
            Severity::Information,
            false,
        )]
    };
    const TOLERATED: &str = "has a mistake, and continue-on-error keeps the run going";
    similar_asserts::assert_eq!(
        actual: [
            statement("continue-on-error: true", &["script-of-some-runs"]),
            statement("env: {}", &["tolerated-script"]),
            statement("env: {}", &["tolerated-script", "script-of-some-runs"]),
        ],
        expected: [
            expected(TOLERATED, "script-of-some-runs is wrong"),
            expected(TOLERATED, "tolerated-script is wrong"),
            expected("can fail the run", "script-of-some-runs is wrong"),
        ]
    );
}

/// The project can call its own action with other inputs, and run its own job elsewhere.
#[test]
fn an_own_step_behind_an_input_or_a_runner_that_the_calls_never_give_keeps_its_failure() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            ".github/workflows/ci.yml",
            include_str!("findings_on_the_calling_line/own-steps-behind-conditions-workflow.yml"),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "tools/setup/action.yml",
            ACTION_WITH_STEPS_FOR_ONE_INPUT_AND_FOR_ONE_SYSTEM,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let own_action = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "tools/setup".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let call = builder.uses_sites()[0].id;
    builder
        .resolve_uses(call, UsesResolution::Action(own_action))
        .unwrap();
    let project = builder.build();
    let findings = [
        (workflow, "script-of-the-workflow"),
        (workflow, "script-that-never-runs"),
        (manifest, "script-of-the-full-mode"),
        (manifest, "script-for-windows"),
    ]
    .into_iter()
    .map(|(document, text)| {
        finding_at(
            &project,
            &FAILURE,
            place_in(&project, document.source(), text),
            text,
        )
    })
    .collect();
    similar_asserts::assert_eq!(
        actual: kept(&project, findings)
            .iter()
            .map(|finding| (
                texts(&project, &[finding.origin()]),
                finding.fails_check()
            ))
            .collect::<Vec<_>>(),
        expected: [
            "script-of-the-workflow",
            "script-of-the-full-mode",
            "script-for-windows",
        ]
        .map(|text| (vec![text.to_owned()], true))
    );
}

#[test]
fn a_mistake_that_github_accepts_is_an_error_on_the_calling_line_when_the_step_can_run() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/calls-in-a-skipped-and-in-a-tolerant-step-workflow.yml"
        ),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    let found = kept(
        &project,
        vec![finding(&project, &MISTAKE, "setup", "description")],
    );
    let described: Vec<_> = found
        .iter()
        .map(|finding| (finding.message(), finding.severity(), finding.fails_check()))
        .collect();
    let mistake = (
        "action \"octo/setup@v1\" has a mistake",
        Severity::Error,
        true,
    );
    similar_asserts::assert_eq!(actual: described, expected: [mistake, mistake]);
}

#[test]
fn a_failure_of_an_action_inside_an_action_names_both_repositories() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/call-of-an-action-that-calls-another-workflow.yml"
        ),
        &[
            action(
                "octo/outer@v1",
                "outer",
                include_str!("findings_on_the_calling_line/action-that-calls-another-action.yml"),
            ),
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let found = kept(
        &project,
        vec![finding(&project, &FAILURE, "setup", "first-script")],
    );
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (finding.message(), finding.help().unwrap()))
            .collect::<Vec<_>>(),
        expected: [(
            "action \"octo/outer@v1\" fails the run",
            "use another version, or report it at https://github.com/octo/setup/issues",
        )]
    );
}

/// The comment after a call names it.
fn comment_after(project: &Project, place: Location) -> &str {
    project.source(place.source).unwrap().text()[place.span.end().to_usize()..]
        .lines()
        .next()
        .unwrap()
        .trim_start_matches(" # ")
}

#[test]
fn a_failure_is_an_error_only_on_a_call_that_every_run_reaches() {
    let project = project_calling(
        include_str!("findings_on_the_calling_line/steps-that-the-run-can-skip-workflow.yml"),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    similar_asserts::assert_eq!(
        actual: effect_at_each_call(&project, &FAILURE, "first-script"),
        expected: [
            fails_the_run("every run"),
            can_fail_the_run("one event"),
            can_fail_the_run("status of the run"),
            (
                "tolerated",
                "action \"octo/setup@v1\" has a mistake, and continue-on-error keeps the run going"
                    .to_owned(),
                Severity::Information,
                false,
            ),
            can_fail_the_run("tolerated in one combination"),
            can_fail_the_run("one combination"),
            can_fail_the_run("needed job on a condition"),
        ]
    );
}

#[test]
fn a_failure_behind_an_own_action_is_an_error_only_when_a_run_of_the_project_reaches_it() {
    let outcome = |workflow: &str| {
        let project = project_with_an_own_action(
            workflow,
            Some(include_str!(
                "findings_on_the_calling_line/own-action-that-calls-another-action.yml"
            )),
            &[action(
                "octo/setup@v1",
                "setup",
                ACTION_WITH_TWO_WRONG_SCRIPTS,
            )],
        );
        kept(
            &project,
            vec![finding(&project, &FAILURE, "setup", "first-script")],
        )
        .iter()
        .map(|finding| {
            (
                finding.message().to_owned(),
                finding.severity(),
                finding.fails_check(),
            )
        })
        .collect::<Vec<_>>()
    };
    let expected = |consequence: &str, severity, fails_check| {
        vec![(
            format!("action \"octo/setup@v1\" {consequence}"),
            severity,
            fails_check,
        )]
    };
    similar_asserts::assert_eq!(
        actual: [
            outcome(include_str!(
                "findings_on_the_calling_line/caller-of-an-own-action-on-every-run-workflow.yml"
            )),
            outcome(include_str!(
                "findings_on_the_calling_line/caller-of-an-own-action-on-one-event-workflow.yml"
            )),
            outcome(include_str!(
                "findings_on_the_calling_line/caller-of-an-own-action-that-tolerates-it-workflow.yml"
            )),
        ],
        expected: [
            expected("fails the run", Severity::Error, true),
            expected(
                "can fail the run",
                Severity::Information,
                false,
            ),
            expected(
                "has a mistake, and continue-on-error keeps the run going",
                Severity::Information,
                false,
            ),
        ]
    );
}

#[test]
fn a_finding_behind_an_own_action_that_only_a_skipped_job_calls_is_dropped() {
    let project = project_with_an_own_action(
        include_str!(
            "findings_on_the_calling_line/caller-of-an-own-action-after-a-skipped-job-workflow.yml"
        ),
        Some(include_str!(
            "findings_on_the_calling_line/own-action-that-calls-another-action.yml"
        )),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    let findings = vec![
        finding(&project, &FAILURE, "setup", "first-script"),
        finding(&project, &MISTAKE, "setup", "description"),
    ];
    similar_asserts::assert_eq!(
        actual: policy_outcome(&project, findings).diagnostics,
        expected: Vec::new()
    );
}

#[test]
fn a_call_through_an_alias_has_its_own_finding_at_the_alias() {
    let project = project_calling(
        include_str!("findings_on_the_calling_line/call-through-an-alias-workflow.yml"),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    let found = kept(
        &project,
        vec![finding(&project, &FAILURE, "setup", "first-script")],
    );
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (
                texts(&project, &[finding.origin()]),
                finding.severity(),
                texts(&project, finding.reported_through()),
                texts(&project, finding.found_inside()),
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                vec!["&Setup octo/setup@v1".to_owned()],
                Severity::Error,
                Vec::new(),
                vec!["first-script".to_owned()],
            ),
            (
                vec!["*Setup".to_owned()],
                Severity::Information,
                Vec::new(),
                vec!["first-script".to_owned()],
            ),
        ]
    );
}

fn effect_at_each_call<'project>(
    project: &'project Project,
    code: &RuleCode,
    text: &str,
) -> Vec<(&'project str, String, Severity, bool)> {
    kept(project, vec![finding(project, code, "setup", text)])
        .iter()
        .map(|finding| {
            (
                comment_after(project, finding.origin()),
                finding.message().to_owned(),
                finding.severity(),
                finding.fails_check(),
            )
        })
        .collect()
}

fn fails_the_run(call: &str) -> (&str, String, Severity, bool) {
    (
        call,
        "action \"octo/setup@v1\" fails the run".to_owned(),
        Severity::Error,
        true,
    )
}

fn can_fail_the_run(call: &str) -> (&str, String, Severity, bool) {
    (
        call,
        "action \"octo/setup@v1\" can fail the run".to_owned(),
        Severity::Information,
        false,
    )
}

#[test]
fn a_step_behind_an_alias_fails_the_run_as_the_job_of_the_alias_runs() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/steps-behind-aliases-in-jobs-that-the-run-can-skip-workflow.yml"
        ),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    similar_asserts::assert_eq!(
        actual: effect_at_each_call(&project, &FAILURE, "first-script"),
        expected: [
            fails_the_run("every run"),
            can_fail_the_run("alias on one event"),
            can_fail_the_run("one event"),
            fails_the_run("alias in every run of a step for one event"),
            fails_the_run("alias in every run of a step in a disabled job"),
        ]
    );
}

#[test]
fn a_finding_at_an_alias_of_several_steps_names_the_action_that_has_the_problem() {
    let project = project_calling(
        include_str!("findings_on_the_calling_line/list-of-steps-behind-aliases-workflow.yml"),
        &[
            action(
                "octo/correct@v1",
                "correct",
                include_str!("findings_on_the_calling_line/correct-action.yml"),
            ),
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let has_a_mistake = |call| {
        (
            call,
            "action \"octo/setup@v1\" has a mistake".to_owned(),
            Severity::Error,
            true,
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            effect_at_each_call(&project, &FAILURE, "first-script"),
            effect_at_each_call(&project, &MISTAKE, "description"),
        ],
        expected: [
            [
                can_fail_the_run("one event"),
                fails_the_run("list in every run"),
                can_fail_the_run("job on one event"),
                can_fail_the_run("alias of the job"),
            ],
            [
                has_a_mistake("one event"),
                has_a_mistake("list in every run"),
                has_a_mistake("job on one event"),
                has_a_mistake("alias of the job"),
            ],
        ]
    );
}

#[test]
fn each_action_behind_an_alias_of_a_list_of_steps_has_its_own_finding_there() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/steps-of-two-actions-behind-an-alias-workflow.yml"
        ),
        &[
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
            action("octo/other@v1", "other", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let findings = ["setup", "other"]
        .into_iter()
        .flat_map(|repository| {
            ["first-script", "second-script"]
                .map(|text| finding(&project, &FAILURE, repository, text))
        })
        .collect();
    let of_the_action = |call, repository: &str| {
        (
            call,
            format!("action \"octo/{repository}@v1\" fails the run"),
            ["first-script", "second-script"]
                .map(|text| place(&project, repository, text))
                .to_vec(),
        )
    };
    similar_asserts::assert_eq!(
        actual: kept(&project, findings)
            .iter()
            .map(|finding| (
                comment_after(&project, finding.origin()),
                finding.message().to_owned(),
                finding.found_inside().to_vec(),
            ))
            .collect::<Vec<_>>(),
        expected: [
            of_the_action("first setup", "setup"),
            of_the_action("first other", "other"),
            of_the_action("list of both", "other"),
            of_the_action("list of both", "setup"),
        ]
    );
}

#[test]
fn each_action_behind_an_alias_has_a_finding_when_both_call_the_same_wrong_action() {
    let action_that_calls_setup =
        include_str!("findings_on_the_calling_line/action-that-calls-another-action.yml");
    let project = project_calling(
        &include_str!(
            "findings_on_the_calling_line/steps-of-two-actions-behind-an-alias-workflow.yml"
        )
        .replace("octo/setup@v1", "octo/outer@v1"),
        &[
            action("octo/outer@v1", "outer", action_that_calls_setup),
            action("octo/other@v1", "other", action_that_calls_setup),
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let found = finding(&project, &FAILURE, "setup", "first-script");
    similar_asserts::assert_eq!(
        actual: kept(&project, vec![found])
            .iter()
            .map(|finding| (
                comment_after(&project, finding.origin()),
                finding.message().to_owned(),
            ))
            .collect::<Vec<_>>(),
        expected: [
            ("first setup", "action \"octo/outer@v1\" fails the run".to_owned()),
            ("first other", "action \"octo/other@v1\" fails the run".to_owned()),
            ("list of both", "action \"octo/other@v1\" fails the run".to_owned()),
            ("list of both", "action \"octo/outer@v1\" fails the run".to_owned()),
        ]
    );
}

#[test]
fn a_step_behind_an_alias_reaches_a_failure_only_on_the_system_of_its_own_job() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/step-for-windows-behind-aliases-on-linux-workflow.yml"
        ),
        &[action(
            "octo/setup@v1",
            "setup",
            include_str!("findings_on_the_calling_line/action-with-a-step-for-windows-action.yml"),
        )],
    );
    similar_asserts::assert_eq!(
        actual: [
            effect_at_each_call(&project, &FAILURE, "script-for-windows"),
            effect_at_each_call(&project, &FAILURE, "script-for-other-systems"),
        ],
        expected: [
            vec![fails_the_run("Windows")],
            vec![fails_the_run("Linux"), fails_the_run("list on Linux")],
        ]
    );
}

/// The job for Windows runs always, and the one for Linux on a tag.
#[test]
fn a_failure_that_one_job_of_a_called_workflow_causes_is_as_certain_as_that_job() {
    const CALLED: &str = "octo/flows/.github/workflows/build.yml@v1";
    let project = project_calling(
        include_str!("findings_on_the_calling_line/workflow-call-workflow.yml"),
        &[
            RemoteFile {
                uses: CALLED,
                repository: "flows",
                path: ".github/workflows/build.yml",
                text: include_str!(
                    "findings_on_the_calling_line/called-workflow-with-a-call-for-each-system-workflow.yml"
                ),
            },
            action("octo/setup@v1", "setup", ACTION_WITH_TWO_WRONG_SCRIPTS),
        ],
    );
    let named_calls: Vec<Location> = project
        .uses_sites()
        .iter()
        .filter(|site| site.specification.text.value == "octo/setup@v1")
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .collect();
    let severity_and_check_result = |call: Location| {
        let finding =
            finding(&project, &FAILURE, "setup", "first-script").with_reported_through(call);
        kept(&project, vec![finding])
            .iter()
            .map(|finding| {
                (
                    texts(&project, &[finding.origin()]),
                    finding.severity(),
                    finding.fails_check(),
                )
            })
            .collect::<Vec<_>>()
    };
    let at_the_call = |severity, fails_check| [(vec![CALLED.to_owned()], severity, fails_check)];
    similar_asserts::assert_eq!(
        actual: named_calls
            .iter()
            .map(|call| (comment_after(&project, *call), severity_and_check_result(*call)))
            .collect::<Vec<_>>(),
        expected: [
            ("Windows", at_the_call(Severity::Error, true).to_vec()),
            (
                "Linux",
                at_the_call(Severity::Information, false).to_vec()
            ),
        ]
    );
}

#[test]
fn a_directive_beside_an_alias_removes_the_finding_of_that_call() {
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/call-through-an-alias-with-a-directive-workflow.yml"
        ),
        &[action(
            "octo/setup@v1",
            "setup",
            ACTION_WITH_TWO_WRONG_SCRIPTS,
        )],
    );
    let found = kept(
        &project,
        vec![finding(&project, &FAILURE, "setup", "first-script")],
    );
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| texts(&project, &[finding.origin()]))
            .collect::<Vec<_>>(),
        expected: [["&Setup octo/setup@v1"]]
    );
}

/// The finding also names the call inside the other repository, which holds no directive.
#[test]
fn a_directive_on_the_line_that_calls_another_repository_suppresses_what_stands_behind_it() {
    let setup = action(
        "octo/setup@v1",
        "setup",
        include_str!("findings_on_the_calling_line/action-with-a-step-for-tags-action.yml"),
    );
    let behind_an_action_of_another_repository = project_calling(
        include_str!(
            "findings_on_the_calling_line/call-of-an-action-that-calls-another-with-a-directive-workflow.yml"
        ),
        &[
            action(
                "octo/outer@v1",
                "outer",
                include_str!("findings_on_the_calling_line/action-that-calls-another-action.yml"),
            ),
            setup,
        ],
    );
    let behind_an_own_action = project_with_an_own_action(
        include_str!(
            "findings_on_the_calling_line/caller-of-an-own-action-on-every-run-workflow.yml"
        ),
        Some(include_str!(
            "findings_on_the_calling_line/own-action-that-calls-another-with-a-directive-action.yml"
        )),
        &[setup],
    );
    let kept_and_suppressed = |project: &Project, text: &str| {
        let finding = project
            .uses_sites()
            .iter()
            .map(|site| Location {
                source: site.location.document.source(),
                span: site.location.span,
            })
            .fold(
                Diagnostic::with_reported_through_replaced_by(
                    finding(project, &FAILURE, "setup", text),
                    Vec::new(),
                ),
                Diagnostic::with_reported_through,
            );
        let outcome = policy_outcome(project, vec![finding]);
        (
            outcome.diagnostics,
            outcome
                .suppressed
                .iter()
                .map(|suppressed| suppressed.diagnostic.message().to_owned())
                .collect::<Vec<_>>(),
        )
    };
    for project in [behind_an_action_of_another_repository, behind_an_own_action] {
        similar_asserts::assert_eq!(
            actual: ["script-of-every-run", "script-of-some-runs"]
                .map(|text| kept_and_suppressed(&project, text)),
            expected: ["script-of-every-run", "script-of-some-runs"]
                .map(|text| (Vec::new(), vec![format!("{text} is wrong")]))
        );
    }
}

#[test]
fn the_cause_of_a_load_failure_takes_the_place_of_the_finding_that_only_names_the_failure() {
    const CALLED: &str = "octo/flows/.github/workflows/build.yml@v1";
    let project = project_calling(
        include_str!("findings_on_the_calling_line/workflow-call-workflow.yml"),
        &[RemoteFile {
            uses: CALLED,
            repository: "flows",
            path: ".github/workflows/build.yml",
            text: include_str!("findings_on_the_calling_line/called-workflow.yml"),
        }],
    );
    let cause = finding(&project, &LOAD_FAILURE, "flows", "runs-on");
    let call = cause.reported_through()[0];
    let failure = Diagnostic::new(
        RuleId::new("sample-rule").unwrap(),
        DiagnosticCode::new(FAILURE_OF_THE_CALLED_FILE.name).unwrap(),
        Severity::Error,
        call,
        "the called workflow fails to load",
    )
    .with_github_rejection(FAILURE_OF_THE_CALLED_FILE.github_rejection)
    .with_related_location(cause.origin());
    let messages = |findings: Vec<Diagnostic>| -> Vec<(String, Option<String>)> {
        kept(&project, findings)
            .iter()
            .map(|finding| {
                (
                    finding.message().to_owned(),
                    finding.cause().map(str::to_owned),
                )
            })
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: [
            messages(vec![failure.clone(), cause]),
            messages(vec![failure]),
        ],
        expected: [
            [(
                format!("reusable workflow \"{CALLED}\" fails the run"),
                Some("runs-on is wrong".to_owned()),
            )],
            [("the called workflow fails to load".to_owned(), None)],
        ]
    );
}

#[test]
fn the_cause_at_an_alias_takes_the_place_of_the_finding_that_names_the_failure_at_its_anchor() {
    const CALLED: &str = "octo/flows/.github/workflows/build.yml@v1";
    let project = project_calling(
        include_str!(
            "findings_on_the_calling_line/workflow-call-through-an-alias-of-another-value-workflow.yml"
        ),
        &[RemoteFile {
            uses: CALLED,
            repository: "flows",
            path: ".github/workflows/build.yml",
            text: include_str!("findings_on_the_calling_line/called-workflow.yml"),
        }],
    );
    let cause = finding(&project, &LOAD_FAILURE, "flows", "runs-on");
    let site = project.uses_sites()[0];
    let failure = Diagnostic::new(
        RuleId::new("sample-rule").unwrap(),
        DiagnosticCode::new(FAILURE_OF_THE_CALLED_FILE.name).unwrap(),
        Severity::Error,
        Location {
            source: site.location.document.source(),
            span: site.location.span,
        },
        "the called workflow fails to load",
    )
    .with_github_rejection(FAILURE_OF_THE_CALLED_FILE.github_rejection)
    .with_related_location(cause.origin())
    .with_reported_through(cause.reported_through()[0]);
    similar_asserts::assert_eq!(
        actual: kept(&project, vec![failure, cause])
            .iter()
            .map(|finding| (texts(&project, &[finding.origin()]), finding.cause()))
            .collect::<Vec<_>>(),
        expected: [(vec!["*Called".to_owned()], Some("runs-on is wrong"))]
    );
}

#[test]
fn severity_overrides_do_not_change_which_calls_reach_a_shared_failure() {
    let workflow =
        include_str!("findings_on_the_calling_line/steps-that-the-run-can-skip-workflow.yml");
    let effects = |workflow: &str, severity| {
        let project = project_calling(
            workflow,
            &[action(
                "octo/setup@v1",
                "setup",
                ACTION_WITH_TWO_WRONG_SCRIPTS,
            )],
        );
        let policy = SuppressionPolicy {
            enablement: RuleEnablement::every_rule_enabled().with_state(
                RuleId::new("sample-rule").unwrap(),
                RuleState::EnabledWithSeverity(severity),
            ),
            ..SuppressionPolicy::default()
        };
        let findings = ["first-script", "second-script"]
            .map(|script| finding(&project, &FAILURE, "setup", script));
        policy_with(&project, findings.to_vec(), &policy)
            .diagnostics
            .into_iter()
            .map(|finding| {
                let failure = finding.github_failure().unwrap();
                (
                    finding.severity(),
                    failure.outcome.unwrap(),
                    finding.fails_check(),
                )
            })
            .collect::<Vec<_>>()
    };
    let promoted = effects(workflow, Severity::Error);
    let downgraded = effects(workflow, Severity::Warning);
    let suppressed = effects(
        &workflow.replace("# every run", "# ignore[sample-rule]"),
        Severity::Error,
    );
    use CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
    use CallChainOutcome::EveryCallInTheChainRuns;
    use CallChainOutcome::FailureToleratedByContinueOnErrorOfStep;
    let expected = [
        EveryCallInTheChainRuns,
        CallDependsOnConditionDecidedAtRuntime,
        CallDependsOnConditionDecidedAtRuntime,
        FailureToleratedByContinueOnErrorOfStep,
        CallDependsOnConditionDecidedAtRuntime,
        CallDependsOnConditionDecidedAtRuntime,
        CallDependsOnConditionDecidedAtRuntime,
    ];
    similar_asserts::assert_eq!(actual: promoted, expected: expected.map(|outcome| (Severity::Error, outcome, outcome == EveryCallInTheChainRuns)));
    similar_asserts::assert_eq!(actual: downgraded, expected: expected.map(|outcome| (Severity::Warning, outcome, false)));
    similar_asserts::assert_eq!(actual: suppressed, expected: promoted[1..]);
}
