use actionlint_semantic::RepositoryFileScope;
use indoc::indoc;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckSettings;
use actionlint::CheckedProject;
use actionlint::check_paths;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::in_memory_check::RemoteDataFromCaller;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::NoGitRepository;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::FixSelection;
use actionlint_diagnostics::SourceEditability;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::plan_fixes;
use actionlint_linter::external::UnavailablePluginLoader;
use actionlint_semantic::cancellation::AnalysisCancellation;

fn no_remote_files(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(RemoteDataFromCaller::new(
        Default::default(),
        Default::default(),
        "offline",
    ))
}

const CONFIGURATION: &str = indoc! {r#"
    lint:
      rules:
        suspicious:
          join-literal: on
"#};

fn check(path: &str, text: &str) -> CheckedProject {
    let file_system = InMemoryFileSystem::new()
        .with_file(&format!("repo/{path}"), text)
        .with_file("repo/.git/HEAD", "")
        .with_file("repo/.github/actionlint.yaml", CONFIGURATION);
    let mut checked = check_paths(
        &CheckEnvironment {
            file_system: &file_system,
            git: &NoGitRepository,
            platform_cache_directory: Some(PathBuf::from("cache")),
            remote_files: &no_remote_files,
            external_rule_provider_loader: &UnavailablePluginLoader,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        },
        &[PathBuf::from("repo")],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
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
    let plan = plan_fixes(
        checked
            .analysis
            .diagnostics
            .iter()
            .map(|finding| finding.diagnostic()),
        selection,
        |source| {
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
        },
    );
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

fn assert_fix_removes_finding(case: &FixCase) {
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
    similar_asserts::assert_eq!(actual: fix.title(), expected: case.title);
    similar_asserts::assert_eq!(actual: fix.applicability(), expected: case.applicability);
    if case.applicability == FixApplicability::NeedsReview {
        similar_asserts::assert_eq!(actual: fixed_text(&checked, FixSelection::SafeFixes), expected: None);
    }
    let after = fixed_text(&checked, FixSelection::SafeFixesAndFixesThatNeedReview).unwrap();
    similar_asserts::assert_eq!(actual: after, expected: case.after);
    let rechecked = check(case.path, &after);
    let after_codes = codes(&rechecked);
    assert!(!after_codes.contains(&target), "{after_codes:?}");
    for code in &after_codes {
        assert!(before_codes.contains(code), "new finding {code:?}");
    }
    similar_asserts::assert_eq!(
        actual: fixed_text(&rechecked, FixSelection::SafeFixesAndFixesThatNeedReview),
        expected: None,
        "a second run finds nothing to fix"
    );
}

#[test]
fn fix_renames_misspelled_manifest_key_to_documented_key() {
    assert_fix_removes_finding(&FixCase {
        path: "action.yml",
        before: indoc! {r#"
            nme: Setup
            description: Sets up
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
        "#},
        rule: "misspelled-action-metadata-key",
        code: "key-one-edit-from-documented-key",
        title: "Rename \"nme\" to \"name\"",
        applicability: FixApplicability::NeedsReview,
        after: indoc! {r#"
            name: Setup
            description: Sets up
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
        "#},
    });
}

const SWAPPED: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        if: ${{ startsWith('refs/tags/', github.ref) }}
        steps:
          - run: echo
"#};

#[test]
fn fix_swaps_back_swapped_starts_with_arguments() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: SWAPPED,
        rule: "swapped-startswith-endswith-arguments",
        code: "literal-searched-for-computed-affix",
        title: "Swap the arguments of startsWith()",
        applicability: FixApplicability::NeedsReview,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                if: ${{ startsWith(github.ref, 'refs/tags/') }}
                steps:
                  - run: echo
        "#},
    });
}

#[test]
fn an_argument_with_escapes_gets_no_swap_fix() {
    let checked = check(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                if: "${{ endsWith('a\tb', github.ref) }}"
                steps:
                  - run: echo
        "#},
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
fn join_of_string_literal_becomes_literal() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ join('a b', ', ') }}
        "#},
        rule: "join-literal",
        code: "join-of-string-literal",
        title: "Replace the join() call with its string literal",
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ 'a b' }}
        "#},
    });
}

#[test]
fn github_url_in_uses_becomes_repository_shorthand() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: https://github.com/actions/checkout@v4
        "#},
        rule: "vendor-lock-in",
        code: "repository-url-in-uses",
        title: "Write \"actions/checkout@v4\"",
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
        "#},
    });
}

#[test]
fn github_url_behind_anchor_and_tag_keeps_anchor_tag_and_quotes() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: &checkout !!str 'https://github.com/actions/checkout@v4'
                  - uses: *checkout
        "#},
        rule: "vendor-lock-in",
        code: "repository-url-in-uses",
        title: "Write \"actions/checkout@v4\"",
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: &checkout !!str 'actions/checkout@v4'
                  - uses: *checkout
        "#},
    });
}

#[test]
fn github_urls_get_fix_where_source_holds_verbatim_value() {
    let checked = check(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: &checkout https://github.com/actions/checkout@v4
                  - uses: *checkout
                  - uses: &setup-node !!str "https://github.com/actions/setup-node@v4"
                  - uses: *setup-node
                  - uses: ! "https://github.com/actions/cache@v4"
                  - uses: "https:\x2F/github.com/actions/upload-artifact@v4"
                  - uses: >-
                      https://github.com/actions/download-artifact@v4
        "#},
    );
    let fixes: Vec<usize> = checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "vendor-lock-in")
        .map(|diagnostic| diagnostic.fixes().len())
        .collect();
    similar_asserts::assert_eq!(actual: fixes, expected: [1, 1, 1, 0, 1]);
    similar_asserts::assert_eq!(
        actual: fixed_text(&checked, FixSelection::SafeFixes).unwrap(),
        expected: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: &checkout actions/checkout@v4
                  - uses: *checkout
                  - uses: &setup-node !!str "actions/setup-node@v4"
                  - uses: *setup-node
                  - uses: ! "actions/cache@v4"
                  - uses: "https:\x2F/github.com/actions/upload-artifact@v4"
                  - uses: >-
                      actions/download-artifact@v4
        "#},
    );
}

#[test]
fn a_github_url_whose_owner_starts_with_a_yaml_indicator_gets_no_fix() {
    let checked = check(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: https://github.com/*owner/repository@v1
        "#},
    );
    let fixes: Vec<usize> = checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "vendor-lock-in")
        .map(|diagnostic| diagnostic.fixes().len())
        .collect();
    similar_asserts::assert_eq!(actual: fixes, expected: [0]);
}

fn builtin_rule_fixtures(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(builtin_rule_fixtures(&path));
        } else if path
            .extension()
            .is_some_and(|extension| extension == "yml" || extension == "yaml")
        {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn syntax_problems(checked: &CheckedProject) -> Vec<(String, String)> {
    checked
        .analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "syntax-check")
        .map(|diagnostic| {
            (
                diagnostic.code().to_string(),
                diagnostic.message().to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_safe_builtin_fixture_fix_adds_no_syntax_problems() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../actionlint-linter/tests/rules/testdata");
    let mut fixed_files = Vec::new();
    for fixture in builtin_rule_fixtures(&fixtures) {
        let text = std::fs::read_to_string(&fixture).unwrap();
        let path = if text.lines().any(|line| line.starts_with("runs:")) {
            "action.yml"
        } else {
            ".github/workflows/fixture.yml"
        };
        let checked = check(path, &text);
        let Some(fixed) = fixed_text(&checked, FixSelection::SafeFixes) else {
            continue;
        };
        let rechecked = check(path, &fixed);
        let before = syntax_problems(&checked);
        for problem in syntax_problems(&rechecked) {
            assert!(
                before.contains(&problem),
                "{}: a safe fix introduced {problem:?} into\n{fixed}",
                fixture.display()
            );
        }
        fixed_files.push(
            fixture
                .strip_prefix(&fixtures)
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
    }
    assert!(
        fixed_files
            .contains(&"vendor_lock_in/github-urls-behind-anchors-tags-and-quotes.yml".to_owned()),
        "{fixed_files:?}"
    );
}

#[test]
fn fix_removes_same_line_unused_suppression_with_leading_spaces() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo  # actionlint:ignore shell-name
        "#},
        rule: "unused-suppression",
        code: "unused-suppression-selector",
        title: "Remove the suppression comment",
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    });
}

#[test]
fn fix_removes_unused_next_line_suppression_with_its_line() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  # actionlint:ignore-next-line shell-name, step-id
                  - run: echo
        "#},
        rule: "unused-suppression",
        code: "unused-suppression-selector",
        title: "Remove the suppression comment",
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    });
}

#[test]
fn fix_removes_unused_selector_beside_used_one_and_keeps_comment() {
    assert_fix_removes_finding(&FixCase {
        path: ".github/workflows/ci.yml",
        before: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    shell: fish # actionlint:ignore shell-name, step-id
        "#},
        rule: "unused-suppression",
        code: "unused-suppression-selector",
        title: r#"Remove "step-id" from the suppression comment"#,
        applicability: FixApplicability::Safe,
        after: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    shell: fish # actionlint:ignore shell-name
        "#},
    });
}
