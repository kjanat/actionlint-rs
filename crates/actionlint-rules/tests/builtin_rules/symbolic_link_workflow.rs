use actionlint_project_model::RepositoryFileMode;
use indoc::indoc;

use crate::common::ProjectFixture;
use crate::common::findings;
use crate::common::texts;

const RULE: &str = "symbolic-link-workflow";

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

#[test]
fn a_workflow_file_that_is_a_symbolic_link_is_reported_and_a_regular_one_is_not() {
    let mut fixture = ProjectFixture::new();
    let linked = fixture.workflow("linked.yml", WORKFLOW);
    fixture.document_repository_path(linked, ".github/workflows/linked.yml");
    fixture.repository_file(
        ".github/workflows/linked.yml",
        RepositoryFileMode::SymbolicLink,
    );
    let regular = fixture.workflow("regular.yml", WORKFLOW);
    fixture.document_repository_path(regular, ".github/workflows/regular.yml");
    fixture.repository_file(
        ".github/workflows/regular.yml",
        RepositoryFileMode::NonExecutableFile,
    );
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("linked.yml", "workflow-file-is-symbolic-link", "")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "\".github/workflows/linked.yml\" is a symbolic link, so GitHub never starts it"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("replace the link with the file it points to")
    );
}
