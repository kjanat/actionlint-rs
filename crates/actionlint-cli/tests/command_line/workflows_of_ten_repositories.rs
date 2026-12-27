use std::path::Path;

use actionlint_project_model::host_ports::CommitId;
use actionlint_project_model::host_ports::RemoteFileContent;
use actionlint_project_model::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::host_ports::RevisionResolution;
use actionlint_project_model::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use serde_json::Value;

use crate::command_line_test_support::ScratchTree;
use crate::command_line_test_support::actionlint_in;
use crate::command_line_test_support::file_at_commit;
use crate::command_line_test_support::github_repository;
use crate::command_line_test_support::text;

/// One `owner/repository ref commit` per line: the commit that each branch and tag in these
/// workflows named on 2026-12-22.
const COMMITS_OF_NAMED_REFERENCES: &str =
    include_str!("fixtures/workflows-of-ten-repositories/commits-of-named-references.txt");

const DATE_OF_THE_RECORDED_COMMITS: &str = "2026-12-22";

fn cache_the_commits_of_named_references(tree: &ScratchTree) {
    for line in COMMITS_OF_NAMED_REFERENCES.lines() {
        let [repository, git_ref, commit] = line.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{line:?} is no \"owner/repository ref commit\"");
        };
        let (owner, name) = repository.split_once('/').unwrap();
        let revision = RemoteRevision {
            repository: github_repository(owner, name),
            git_ref: git_ref.to_owned(),
        };
        let commit = CommitId::parse(commit).unwrap();
        let warming = tree.warming_cache(
            InMemoryRemoteRepositoryFiles::new().with_revision(&revision, commit.clone()),
        );
        similar_asserts::assert_eq!(
            actual: warming.resolve_revision(&revision),
            expected: Ok(RevisionResolution::Commit(commit)),
        );
    }
}

/// `downloaded_files` lists each file that the check asks GitHub for, at its commit. The `text` is
/// `null` for a path that the repository doesn't have.
fn cache_the_downloaded_files(tree: &ScratchTree, downloaded_files: &str) {
    let files: Vec<Value> = serde_json::from_str(downloaded_files).unwrap();
    for file in &files {
        let field = |name: &str| file[name].as_str().unwrap();
        let (owner, name) = field("repository").split_once('/').unwrap();
        let location = file_at_commit(
            github_repository(owner, name),
            field("commit"),
            field("path"),
        );
        match file["text"].as_str() {
            Some(text) => tree.warm_cache_with_file_at_commit(&location, text),
            None => similar_asserts::assert_eq!(
                actual: tree
                    .warming_cache(InMemoryRemoteRepositoryFiles::new())
                    .fetch_file(&location),
                expected: Ok(RemoteFileContent::NotFound),
            ),
        }
    }
}

fn report_on(repository: &str, workflow: &str, downloaded_files: &str) -> String {
    let tree = ScratchTree::in_target_directory(&format!("ten-repositories-{repository}"));
    cache_the_commits_of_named_references(&tree);
    cache_the_downloaded_files(&tree, downloaded_files);
    let output = actionlint_in(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/command_line/fixtures/workflows-of-ten-repositories")
            .join(repository),
    )
    .args([
        "check",
        "--no-config",
        "--offline",
        "--as-of",
        DATE_OF_THE_RECORDED_COMMITS,
        "--output",
        "text",
        "--cache-directory",
    ])
    .arg(tree.cache_directory())
    .arg(workflow)
    .output()
    .expect("start the actionlint binary");
    format!(
        "{}{}exit code {}\n",
        text(&output.stdout),
        text(&output.stderr),
        output.status.code().unwrap(),
    )
}

macro_rules! report_tests {
    ($($test:ident: $repository:literal, $workflow:literal;)+) => {
        $(
            #[test]
            fn $test() {
                similar_asserts::assert_eq!(
                    actual: report_on(
                        $repository,
                        $workflow,
                        include_str!(concat!(
                            "fixtures/workflows-of-ten-repositories/",
                            $repository,
                            "-downloaded-files.json"
                        )),
                    ),
                    expected: include_str!(concat!(
                        "fixtures/workflows-of-ten-repositories/",
                        $repository,
                        ".txt"
                    )),
                );
            }
        )+
    };
}

report_tests! {
    the_report_on_actions_shells: "actions-shells", ".github/workflows/ci.yml";
    the_report_on_dreamcli: "dreamcli", ".github/workflows/publish.yml";
    the_report_on_kprint: "kprint", ".github/workflows/publish.yml";
    the_report_on_mosaic: "mosaic", ".github/workflows/crates-io.yml";
    the_report_on_notso_glb: "notso-glb", ".github/workflows/pr-test-comment.yml";
    the_report_on_powershell_formatter: "powershell-formatter", ".github/workflows/release.yml";
    the_report_on_runner: "runner", ".github/workflows/pages.yml";
    the_report_on_shellcheck_rs: "shellcheck-rs", ".github/workflows/shells.yml";
    the_report_on_udm_iptv: "udm-iptv", ".github/workflows/unifi-os.yml";
    the_report_on_vet_med_tracker: "vet-med-tracker", ".github/workflows/deploy-production.yml";
}
