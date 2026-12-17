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

fn checked(workflow: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(WORKFLOW, workflow)
        .with_file("repo/local/action.yml", ACTION);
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

fn rule_codes(checked: &CheckedProject) -> Vec<String> {
    checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            ["workspace-relative-uses", "missing-local-action"]
                .contains(&diagnostic.rule().as_str())
        })
        .map(|diagnostic| format!("{}/{}", diagnostic.rule(), diagnostic.code()))
        .collect()
}

/// `actions/checkout` with `path: src` puts this repository into `src` of the workspace, so
/// `./src/local` runs `local` of this repository.
#[test]
fn a_check_fix_and_check_of_a_workspace_path_under_a_checkout_directory_reaches_the_same_action() {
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
    let before = checked(workflow);
    let edits: Vec<_> = before
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "workspace-relative-uses")
        .flat_map(|diagnostic| diagnostic.fixes())
        .flat_map(|fix| fix.edits().iter().cloned())
        .collect();
    let fixed = apply_text_edits(workflow, &edits).unwrap();
    let after = checked(&fixed);
    similar_asserts::assert_eq!(
        actual: (
            rule_codes(&before),
            manifest_of_the_local_action(&before.project),
            fixed.clone(),
            rule_codes(&after),
            manifest_of_the_local_action(&after.project),
        ),
        expected: (
            vec!["workspace-relative-uses/workspace-path-without-a-known-checkout".to_owned()],
            None,
            workflow.replace("./src/local", "$/local"),
            Vec::new(),
            Some("repo/local/action.yml".to_owned()),
        )
    );
}
