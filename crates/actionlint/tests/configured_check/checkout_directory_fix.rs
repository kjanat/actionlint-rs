use std::path::PathBuf;

use actionlint::fix_application::apply_text_edits;
use actionlint::project_model::{ActionDeclaration, Project, UsesResolution};
use actionlint::{
    CheckedProject, CommandLineSettings, InMemoryFileSystem, check_paths_with_configuration,
};
use indoc::indoc;

use super::{environment, no_remote_files};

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
    check_paths_with_configuration(
        &environment(
            &file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from(WORKFLOW)],
        &CommandLineSettings::default(),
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

type CheckFixAndCheck = (
    Option<String>,
    Vec<(String, String)>,
    String,
    Option<String>,
    Vec<(String, String)>,
);

fn check_fix_and_check(local: &str, local_under_src: &str) -> CheckFixAndCheck {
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
    let before = checked(workflow, local, local_under_src);
    let edits: Vec<_> = before
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "workspace-relative-uses")
        .flat_map(|diagnostic| diagnostic.fixes())
        .flat_map(|fix| fix.edits().iter().cloned())
        .collect();
    let fixed = apply_text_edits(workflow, &edits).unwrap();
    let after = checked(&fixed, local, local_under_src);
    (
        manifest_of_the_local_action(&before.project),
        findings_by_file(&before),
        fixed,
        manifest_of_the_local_action(&after.project),
        findings_by_file(&after),
    )
}

/// `actions/checkout` with `path: src` puts this repository into `src` of the workspace, so
/// `./src/local` runs `local` of this repository.
#[test]
fn a_check_fix_and_check_of_a_workspace_path_under_a_checkout_directory_follows_its_action() {
    let local = || Some("repo/local/action.yml".to_owned());
    let workspace_path = || {
        (
            "repo/.github/workflows/ci.yml".to_owned(),
            "workspace-relative-uses/workspace-path-without-a-known-checkout".to_owned(),
        )
    };
    let local_without_steps = || {
        (
            "repo/local/action.yml".to_owned(),
            "syntax-check/missing-required-key".to_owned(),
        )
    };
    let fixed = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
                with: {path: src}
              - uses: $/local
    "#}
    .to_owned();
    similar_asserts::assert_eq!(
        actual: [
            check_fix_and_check(ACTION_WITHOUT_STEPS, ACTION),
            check_fix_and_check(ACTION, ACTION_WITHOUT_STEPS),
        ],
        expected: [
            (
                local(),
                vec![workspace_path(), local_without_steps()],
                fixed.clone(),
                local(),
                vec![local_without_steps()],
            ),
            (local(), vec![workspace_path()], fixed, local(), Vec::new()),
        ]
    );
}
