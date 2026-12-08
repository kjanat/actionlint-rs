use std::path::{Path, PathBuf};

use actionlint::diagnostic::FixApplicability;
use actionlint::fix_application::{FixSelection, SourceEditability, apply_text_edits, plan_fixes};
use actionlint::{
    CheckEnvironment, CheckedProject, CommandLineSettings, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles, PluginLimits, PluginSupport, RemoteFileCachePolicy,
    RemoteRepositoryFiles, check_paths_with_configuration,
};
use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing,
};

struct OutsideGit;

impl GitRepository for OutsideGit {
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

fn no_remote_files(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

const CONFIGURATION: &str = "lint:\n  rules:\n    suspicious:\n      join-literal: on\n";

fn check(path: &str, text: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file(&format!("repo/{path}"), text)
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/actionlint.yaml", CONFIGURATION);
    let mut checked = check_paths_with_configuration(
        &CheckEnvironment {
            file_system: &file_system,
            git: &OutsideGit,
            platform_cache_directory: Some(PathBuf::from("cache")),
            remote_files: &no_remote_files,
            plugins: PluginSupport::RunComponents {
                limits: PluginLimits::default(),
            },
        },
        &[PathBuf::from("repo")],
        &CommandLineSettings::default(),
    )
    .unwrap();
    checked.remove(0)
}

fn codes(checked: &CheckedProject) -> Vec<(String, String)> {
    checked
        .analysis
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.rule().to_string(), diagnostic.code().to_string()))
        .collect()
}

fn fixed_text(checked: &CheckedProject, selection: FixSelection) -> Option<String> {
    let plan = plan_fixes(&checked.analysis.diagnostics, selection, |source| {
        if checked
            .project
            .documents()
            .iter()
            .any(|document| document.source().id() == source)
        {
            SourceEditability::Editable
        } else {
            SourceEditability::NotEditable
        }
    });
    let (source, edits) = plan.edited_sources().next()?;
    let text = checked.project.source(source)?.text();
    Some(apply_text_edits(text, edits).unwrap())
}

struct FixCase {
    path: &'static str,
    before: &'static str,
    rule: &'static str,
    code: &'static str,
    title: &'static str,
    applicability: FixApplicability,
    after: &'static str,
}

fn assert_fix_removes_the_finding(case: &FixCase) {
    let checked = check(case.path, case.before);
    let target = (case.rule.to_owned(), case.code.to_owned());
    let before_codes = codes(&checked);
    assert!(before_codes.contains(&target), "{before_codes:?}");
    let diagnostic = checked
        .analysis
        .diagnostics
        .iter()
        .find(|diagnostic| {
            diagnostic.rule().as_str() == case.rule && diagnostic.code().as_str() == case.code
        })
        .unwrap();
    let fix = diagnostic.fixes().first().unwrap();
    assert_eq!(fix.title(), case.title);
    assert_eq!(fix.applicability(), case.applicability);
    if case.applicability == FixApplicability::NeedsReview {
        assert_eq!(fixed_text(&checked, FixSelection::SafeFixes), None);
    }
    let after = fixed_text(&checked, FixSelection::SafeFixesAndFixesThatNeedReview).unwrap();
    assert_eq!(after, case.after);
    let rechecked = check(case.path, &after);
    let after_codes = codes(&rechecked);
    assert!(!after_codes.contains(&target), "{after_codes:?}");
    for code in &after_codes {
        assert!(before_codes.contains(code), "new finding {code:?}");
    }
    assert_eq!(
        fixed_text(&rechecked, FixSelection::SafeFixesAndFixesThatNeedReview),
        None,
        "a second run finds nothing to fix"
    );
}

#[test]
fn a_misspelled_manifest_key_is_renamed_to_the_documented_key() {
    assert_fix_removes_the_finding(&FixCase {
        path: "action.yml",
        before: "nme: Setup\ndescription: Sets up\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: bash\n",
        rule: "misspelled-action-metadata-key",
        code: "key-one-edit-from-documented-key",
        title: "Rename \"nme\" to \"name\"",
        applicability: FixApplicability::NeedsReview,
        after: "name: Setup\ndescription: Sets up\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: bash\n",
    });
}

const SWAPPED: &str = "on: push
permissions: {}
jobs:
  build:
    runs-on: ubuntu-latest
    if: ${{ startsWith('refs/tags/', github.ref) }}
    steps:
      - run: echo
";

#[test]
fn swapped_starts_with_arguments_are_swapped_back() {
    assert_fix_removes_the_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: SWAPPED,
        rule: "swapped-startswith-endswith-arguments",
        code: "literal-searched-for-computed-affix",
        title: "Swap the arguments of startsWith()",
        applicability: FixApplicability::NeedsReview,
        after: "on: push
permissions: {}
jobs:
  build:
    runs-on: ubuntu-latest
    if: ${{ startsWith(github.ref, 'refs/tags/') }}
    steps:
      - run: echo
",
    });
}

#[test]
fn an_argument_with_escapes_gets_no_swap_fix() {
    let checked = check(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    if: \"${{ endsWith('a\\tb', github.ref) }}\"\n    steps:\n      - run: echo\n",
    );
    let diagnostic = checked
        .analysis
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.rule().as_str() == "swapped-startswith-endswith-arguments")
        .unwrap();
    assert!(diagnostic.fixes().is_empty());
}

#[test]
fn a_join_of_a_string_literal_becomes_the_literal() {
    assert_fix_removes_the_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ join('a b', ', ') }}\n",
        rule: "join-literal",
        code: "join-of-string-literal",
        title: "Replace the join() call with its string literal",
        applicability: FixApplicability::Safe,
        after: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ 'a b' }}\n",
    });
}

#[test]
fn a_github_url_in_uses_becomes_the_repository_shorthand() {
    assert_fix_removes_the_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: https://github.com/actions/checkout@v4\n",
        rule: "vendor-lock-in",
        code: "repository-url-in-uses",
        title: "Write \"actions/checkout@v4\"",
        applicability: FixApplicability::Safe,
        after: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
    });
}

#[test]
fn an_unused_suppression_on_the_same_line_is_removed_with_its_leading_spaces() {
    assert_fix_removes_the_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo  # actionlint:ignore shell-name\n",
        rule: "unused-suppression",
        code: "unused-suppression-selector",
        title: "Remove the suppression comment",
        applicability: FixApplicability::Safe,
        after: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
    });
}

#[test]
fn an_unused_next_line_suppression_is_removed_with_its_line() {
    assert_fix_removes_the_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      # actionlint:ignore-next-line shell-name, step-id\n      - run: echo\n",
        rule: "unused-suppression",
        code: "unused-suppression-selector",
        title: "Remove the suppression comment",
        applicability: FixApplicability::Safe,
        after: "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
    });
}

#[test]
fn a_suppression_with_a_used_selector_keeps_its_comment() {
    let checked = check(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n        shell: fish # actionlint:ignore shell-name, step-id\n",
    );
    let unused: Vec<_> = checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
        .collect();
    assert!(!unused.is_empty());
    assert!(
        unused
            .iter()
            .all(|diagnostic| diagnostic.fixes().is_empty())
    );
}
