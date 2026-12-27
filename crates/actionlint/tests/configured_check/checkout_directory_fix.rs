use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint::CheckedProject;
use actionlint::check_paths;
use actionlint::memory::InMemoryFileSystem;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::Project;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::cancellation::AnalysisCancellation;
use indoc::indoc;

use super::environment;
use super::no_remote_files;

const WORKFLOW: &str = "repo/.github/workflows/ci.yml";

const ACTION: &str = indoc! {r#"
    name: local
    description: test
    runs:
      using: composite
      steps:
        - run: echo
          shell: bash
"#};

const ACTION_WITHOUT_STEPS: &str = indoc! {r#"
    name: local
    description: test
    runs:
      using: composite
"#};

fn checked(workflow: &str, local: &str, local_under_src: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(WORKFLOW, workflow)
        .with_file("repo/local/action.yml", local)
        .with_file("repo/src/local/action.yml", local_under_src);
    check_paths(
        &environment(
            &file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from(WORKFLOW)],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap()
    .into_iter()
    .next()
    .unwrap()
}

fn manifest_of_the_local_action(project: &Project) -> Option<String> {
    let site = project
        .uses_sites()
        .into_iter()
        .find(|site| site.specification.text.value.ends_with("local"))?;
    let UsesResolution::Action(action) = project.uses_resolution(site.id)? else {
        return None;
    };
    let ActionDeclaration::ManifestFile { manifest } = project.action(action)?.declaration else {
        return None;
    };
    Some(project.document(manifest)?.source().name().to_owned())
}

fn findings_by_file(checked: &CheckedProject) -> Vec<(String, String)> {
    checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            [
                "workspace-relative-uses",
                "missing-local-action",
                "syntax-check",
            ]
            .contains(&diagnostic.rule().as_str())
        })
        .map(|diagnostic| {
            (
                checked
                    .project
                    .source(diagnostic.origin().source)
                    .map(|source| source.name().to_owned())
                    .unwrap_or_default(),
                format!("{}/{}", diagnostic.rule(), diagnostic.code()),
            )
        })
        .collect()
}

/// `actions/checkout` with `path: src` puts this repository into `src` of the workspace, so
/// `./src/local` runs `local` of this repository.
#[test]
fn a_workspace_path_under_a_checkout_directory_runs_its_action_without_a_finding() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
                with: {path: src}
              - uses: ./src/local
    "#};
    let manifest_and_findings = |local: &str, local_under_src: &str| {
        let checked = checked(workflow, local, local_under_src);
        (
            manifest_of_the_local_action(&checked.project),
            findings_by_file(&checked),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            manifest_and_findings(ACTION_WITHOUT_STEPS, ACTION),
            manifest_and_findings(ACTION, ACTION_WITHOUT_STEPS),
        ],
        expected: [
            (
                Some("repo/local/action.yml".to_owned()),
                vec![(
                    "repo/local/action.yml".to_owned(),
                    "syntax-check/missing-required-key".to_owned(),
                )],
            ),
            (Some("repo/local/action.yml".to_owned()), Vec::new()),
        ]
    );
}
