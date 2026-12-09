use std::path::Path;

use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles,
};
use actionlint_project_discovery::discover_directory_selecting;
use actionlint_project_model::{InvocationKind, Project, UsesResolution};
use actionlint_reference_resolution::resolve_references;
use indoc::indoc;

struct DirectoryOutsideEveryGitWorkingTree;

impl GitRepository for DirectoryOutsideEveryGitWorkingTree {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolvedCallee {
    Action,
    ReusableWorkflowFile(String),
    LocalWorkflowFileMissing,
    DependsOnCallerCheckout,
    NothingResolved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UsesSiteResolution {
    invocation: InvocationKind,
    uses: String,
    callee: ResolvedCallee,
}

fn resolution_of_each_uses_site(project: &Project) -> Vec<UsesSiteResolution> {
    project
        .uses_sites()
        .into_iter()
        .map(|site| UsesSiteResolution {
            invocation: site.id.invocation,
            uses: site.specification.text.value.clone(),
            callee: match project.uses_resolution(site.id) {
                Some(UsesResolution::Action(_)) => ResolvedCallee::Action,
                Some(UsesResolution::ReusableWorkflow(workflow)) => {
                    ResolvedCallee::ReusableWorkflowFile(
                        project
                            .document(workflow)
                            .unwrap()
                            .source()
                            .name()
                            .to_owned(),
                    )
                }
                Some(UsesResolution::LocalWorkflowFileMissing) => {
                    ResolvedCallee::LocalWorkflowFileMissing
                }
                Some(UsesResolution::DependsOnCallerCheckout) => {
                    ResolvedCallee::DependsOnCallerCheckout
                }
                None => ResolvedCallee::NothingResolved,
            },
        })
        .collect()
}

const CALLED_WORKFLOW: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          name:
            type: string
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

const STEP_AND_JOB_SHARE_AN_ANCHORED_USES: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      step:
        runs-on: ubuntu-latest
        steps:
          - uses: &called ./.github/workflows/called.yml
      call:
        uses: *called
"#};

const STEP_AND_JOB_COPY_THE_USES: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      step:
        runs-on: ubuntu-latest
        steps:
          - uses: ./.github/workflows/called.yml
      call:
        uses: ./.github/workflows/called.yml
"#};

#[test]
fn a_step_and_a_job_that_share_an_anchored_uses_resolve_separately() {
    for calling_workflow in [
        STEP_AND_JOB_SHARE_AN_ANCHORED_USES,
        STEP_AND_JOB_COPY_THE_USES,
    ] {
        let files = InMemoryFileSystem::new()
            .with_file("repo/.github/workflows/ci.yml", calling_workflow)
            .with_file("repo/.github/workflows/called.yml", CALLED_WORKFLOW);
        let discovered = discover_directory_selecting(
            &files,
            &DirectoryOutsideEveryGitWorkingTree,
            Path::new("repo"),
            &|_| true,
        )
        .unwrap();
        let project =
            resolve_references(discovered, &files, &InMemoryRemoteRepositoryFiles::new()).unwrap();
        similar_asserts::assert_eq!(
            actual: resolution_of_each_uses_site(&project),
            expected: [
                UsesSiteResolution {
                    invocation: InvocationKind::StepCallsAction,
                    uses: "./.github/workflows/called.yml".to_owned(),
                    callee: ResolvedCallee::NothingResolved,
                },
                UsesSiteResolution {
                    invocation: InvocationKind::JobCallsReusableWorkflow,
                    uses: "./.github/workflows/called.yml".to_owned(),
                    callee: ResolvedCallee::ReusableWorkflowFile(
                        "repo/.github/workflows/called.yml".to_owned()
                    ),
                },
            ],
            "{calling_workflow}"
        );
    }
}
