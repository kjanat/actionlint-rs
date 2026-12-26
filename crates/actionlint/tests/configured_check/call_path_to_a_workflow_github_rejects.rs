use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint::check_paths_with_configuration;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::host_ports::RemoteFileCachePolicy;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_model::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use indoc::formatdoc;
use indoc::indoc;

use super::environment;
use super::no_remote_files;

fn repository_of(files: &[(&str, &str)]) -> InMemoryFileSystem {
    files.iter().fold(
        InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        |file_system, (name, text)| {
            file_system.with_file(&format!("repo/.github/workflows/{name}"), *text)
        },
    )
}

fn findings_of_the_entry(files: &[(&str, &str)]) -> Vec<String> {
    let (entry, _) = files[0];
    findings_of(&repository_of(files), entry, &CheckSettings::default())
}

/// The place of each error, the calls that lead to it and what is wrong there.
fn findings_of(
    file_system: &InMemoryFileSystem,
    entry: &str,
    settings: &CheckSettings,
) -> Vec<String> {
    findings_with_remote_files(file_system, &no_remote_files, entry, settings)
}

fn findings_with_remote_files(
    file_system: &InMemoryFileSystem,
    remote_files: &dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    entry: &str,
    settings: &CheckSettings,
) -> Vec<String> {
    let checked = check_paths_with_configuration(
        &environment(
            file_system,
            remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from(format!("repo/.github/workflows/{entry}"))],
        settings,
    )
    .unwrap();
    checked
        .iter()
        .flat_map(|checked| {
            let place = |location: &Location| {
                let source = checked.project.source(location.source).unwrap();
                let file = source.name().rsplit('/').next().unwrap();
                let text = source.slice(location.span).unwrap();
                format!("{file} {text}")
            };
            checked
                .analysis
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity() == Severity::Error)
                .map(move |diagnostic| {
                    let calls: String = diagnostic
                        .reported_through()
                        .iter()
                        .map(|call| format!(", called at {}", place(call)))
                        .collect();
                    let cause = diagnostic.cause().map_or_else(String::new, |cause| {
                        let failing = place(&diagnostic.found_inside()[0]);
                        format!(", because of {failing}: {cause}")
                    });
                    format!(
                        "{}{calls}: {}{cause}",
                        place(&diagnostic.origin()),
                        diagnostic.message()
                    )
                })
        })
        .collect()
}

macro_rules! probe {
    ($file:literal) => {
        (
            $file,
            include_str!(concat!(
                "../../../actionlint-conformance-testing/probes/github/2026-12-16-call-chain-to-a-workflow-github-rejects/",
                $file
            )),
        )
    };
}

/// GitHub rejected the entry of run 49801519527, whose wrapper calls a workflow with `bogus: 1`,
/// and the caller of run 49801519262, whose callee has `on: {workflow_call: {}, pull_request:}`.
/// The entry of run 49801519941 called a valid callee through a wrapper and ran.
#[test]
fn a_check_of_the_entry_alone_reports_a_workflow_github_rejects_anywhere_on_its_call_path() {
    similar_asserts::assert_eq!(
        actual: [
            findings_of_the_entry(&[
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key.yml"),
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key-wrapper.yml"),
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key-callee.yml"),
            ]),
            findings_of_the_entry(&[
                probe!("probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon.yml"),
                probe!("probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon-callee.yml"),
            ]),
            findings_of_the_entry(&[
                probe!("probe-entry-through-a-wrapper-control.yml"),
                probe!("probe-entry-through-a-wrapper-control-wrapper.yml"),
                probe!("probe-entry-through-a-wrapper-control-callee.yml"),
            ]),
        ],
        expected: [
            vec![
                concat!(
                    "probe-entry-through-a-wrapper-to-an-unknown-root-key-callee.yml bogus",
                    ", called at probe-entry-through-a-wrapper-to-an-unknown-root-key.yml ",
                    "./.github/workflows/probe-entry-through-a-wrapper-to-an-unknown-root-key-wrapper.yml",
                    ", called at probe-entry-through-a-wrapper-to-an-unknown-root-key-wrapper.yml ",
                    "./.github/workflows/probe-entry-through-a-wrapper-to-an-unknown-root-key-callee.yml",
                    r#": unknown key "bogus" in the workflow"#
                )
                .to_owned()
            ],
            vec![
                concat!(
                    "probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon-callee.yml pull_request:",
                    ", called at probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon.yml ",
                    "./.github/workflows/probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon-callee.yml",
                    r#": missing space after "pull_request:""#
                )
                .to_owned()
            ],
            Vec::new(),
        ]
    );
}

/// GitHub ran a strategy with an inserted `max-parallel`: run 48331006818 of
/// kjanat/action-ref-lab. A matrix whose `${{ insert }}` repeats an axis loads, and the run fails
/// at startup.
#[test]
fn a_check_of_the_caller_alone_loads_a_callee_with_an_inserted_strategy_key_or_a_repeated_axis() {
    let caller = (
        "caller.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/callee.yml
        "#},
    );
    let callee_with_matrix = |matrix: &'static str| ("callee.yml", matrix);
    similar_asserts::assert_eq!(
        actual: [
            findings_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          fail-fast: true
                          ${{ insert }}:
                            max-parallel: 2
                          matrix:
                            os: [literal]
                        steps:
                          - run: echo
                "#}),
            ]),
            findings_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          matrix:
                            os: [a]
                            ${{ insert }}:
                              os: [b]
                        steps:
                          - run: echo
                "#}),
            ]),
            findings_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          matrix:
                            ${{ insert }}:
                              os: [b]
                            os: [a]
                        steps:
                          - run: echo
                "#}),
            ]),
        ],
        expected: [Vec::<String>::new(), Vec::new(), Vec::new()]
    );
}

#[test]
fn a_check_of_the_entry_alone_reports_a_wrapper_that_calls_a_workflow_outside_the_workflows_directory()
 {
    let file_system = repository_of(&[
        (
            "entry.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/wrapper.yml
            "#},
        ),
        (
            "wrapper.yml",
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  call:
                    uses: ./outside.yml
            "#},
        ),
    ])
    .with_file(
        "repo/outside.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings_of(&file_system, "entry.yml", &CheckSettings::default()),
        expected: [concat!(
            "wrapper.yml ./outside.yml, called at entry.yml ./.github/workflows/wrapper.yml",
            r#": "./outside.yml" must be directly in .github/workflows"#
        )]
    );
}

fn entry_that_reaches_an_unknown_key_through_a_wrapper() -> InMemoryFileSystem {
    let calls = |event: &str, file: &str| {
        formatdoc! {r#"
            on: {event}
            permissions: {{}}
            jobs:
              call:
                uses: ./.github/workflows/{file}
        "#}
    };
    let entry = calls("push", "wrapper.yml");
    let wrapper = calls("workflow_call", "callee.yml");
    repository_of(&[
        ("entry.yml", &entry),
        ("wrapper.yml", &wrapper),
        (
            "callee.yml",
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  deploy:
                    runs-on: ubuntu-latest
                    steps:
                      - run: make deploy
                        working-dir: site
            "#},
        ),
    ])
}

#[test]
fn a_check_of_the_entry_alone_reports_the_mistake_in_its_own_file_with_each_call_that_leads_to_it()
{
    similar_asserts::assert_eq!(
        actual: findings_of(
            &entry_that_reaches_an_unknown_key_through_a_wrapper(),
            "entry.yml",
            &CheckSettings::default()
        ),
        expected: [concat!(
            "callee.yml working-dir",
            ", called at entry.yml ./.github/workflows/wrapper.yml",
            ", called at wrapper.yml ./.github/workflows/callee.yml",
            r#": "working-dir" should be "working-directory""#
        )]
    );
}

#[test]
fn a_rule_that_is_off_leaves_one_finding_at_the_entry_with_the_mistake_as_its_cause() {
    let file_system = entry_that_reaches_an_unknown_key_through_a_wrapper().with_file(
        "repo/.github/actionlint.yml",
        indoc! {r#"
            lint:
              rules:
                disable: [syntax-check]
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings_of(&file_system, "entry.yml", &CheckSettings::default()),
        expected: [concat!(
            r#"entry.yml ./.github/workflows/wrapper.yml: workflow "./.github/workflows/wrapper.yml" can't start"#,
            r#", because of callee.yml working-dir: "working-dir" should be "working-directory""#
        )]
    );
}

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn workflow_calling(event: &str, called: &str) -> String {
    formatdoc! {r#"
        on: {event}
        permissions: {{}}
        jobs:
          call:
            uses: {called}
    "#}
}

const REMOTE_WORKFLOW_WITH_AN_UNKNOWN_KEY: &str = indoc! {r#"
    on: workflow_call
    permissions: {}
    jobs:
      deploy:
        runs-on: ubuntu-latest
        steps:
          - run: make deploy
            working-dir: site
"#};

/// `octo/shared` has `release.yml`, which calls the broken `deploy.yml` of the same repository.
fn shared_workflows(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    let location = |path: &str| RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: "octo".to_owned(),
                name: "shared".to_owned(),
            },
            git_ref: COMMIT.to_owned(),
        },
        path: path.to_owned(),
    };
    Box::new(
        InMemoryRemoteRepositoryFiles::new()
            .with_file(
                &location(".github/workflows/release.yml"),
                workflow_calling("workflow_call", "./.github/workflows/deploy.yml"),
            )
            .with_file(
                &location(".github/workflows/deploy.yml"),
                REMOTE_WORKFLOW_WITH_AN_UNKNOWN_KEY,
            ),
    )
}

#[test]
fn a_mistake_behind_a_call_of_another_repository_is_reported_once_at_the_line_the_reader_can_edit()
{
    let remote = format!("octo/shared/.github/workflows/release.yml@{COMMIT}");
    let directly = workflow_calling("push", &remote);
    let through_a_local_wrapper = workflow_calling("push", "./.github/workflows/wrapper.yml");
    let wrapper = workflow_calling("workflow_call", &remote);
    let configurations = [
        "lint: {}\n",
        concat!("lint:\n", "  rules:\n", "    disable: [syntax-check]\n"),
    ];
    let checked = |files: &[(&str, &str)], configuration: &str| {
        findings_with_remote_files(
            &repository_of(files).with_file("repo/.github/actionlint.yml", configuration),
            &shared_workflows,
            "entry.yml",
            &CheckSettings::default(),
        )
    };
    let cause = format!(
        r#"because of deploy.yml@{COMMIT} working-dir: "working-dir" should be "working-directory""#
    );
    let shown = "octo/shared/.github/workflows/release.yml";
    let wrapper_path = "./.github/workflows/wrapper.yml";
    similar_asserts::assert_eq!(
        actual: configurations.map(|configuration| [
            checked(&[("entry.yml", &directly)], configuration),
            checked(
                &[
                    ("entry.yml", &through_a_local_wrapper),
                    ("wrapper.yml", &wrapper)
                ],
                configuration
            ),
        ]),
        expected: [
            [
                vec![format!(r#"entry.yml {remote}: reusable workflow "{shown}" fails the run, {cause}"#)],
                vec![format!(r#"wrapper.yml {remote}: reusable workflow "{shown}" fails the run, {cause}"#)],
            ],
            [
                vec![format!(r#"entry.yml {remote}: workflow "{remote}" can't start, {cause}"#)],
                vec![format!(
                    r#"entry.yml {wrapper_path}: workflow "{wrapper_path}" can't start, {cause}"#
                )],
            ],
        ]
    );
}
