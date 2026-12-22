use std::path::Path;

use actionlint_host_interfaces::{
    CommitId, InMemoryRemoteRepositoryFiles, RemoteRepositoryFiles, RemoteRevision,
    RevisionResolution,
};

use crate::command_line_test_support::{ScratchTree, actionlint_in, github_repository, text};

/// One `owner/repository ref commit` per line: the commit that each branch and tag in these
/// workflows named on 2026-12-22. The check downloads the actions at those commits from GitHub.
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

fn report_on(repository: &str, workflow: &str) -> String {
    let tree = ScratchTree::in_target_directory(&format!("ten-repositories-{repository}"));
    cache_the_commits_of_named_references(&tree);
    let output = actionlint_in(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/command_line/fixtures/workflows-of-ten-repositories")
            .join(repository),
    )
    .args([
        "check",
        "--no-config",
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
                    actual: report_on($repository, $workflow),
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
