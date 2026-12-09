use actionlint_source_text::{ByteOffset, Span};
use indoc::indoc;

use crate::{
    CharacterClass, CharacterRange, FilterPattern, FilterPatternKind, FilterPatternList,
    FilterPatternPolarity, FilterPatternProblem, FilterPatternProblemKind,
    GitReferenceNameViolation, LiteralCharacter, PatternElement, RepeatedAtom, Repetition,
    parse_filter_pattern,
};

const ALL_KINDS: [(&str, FilterPatternKind); 3] = [
    ("ref", FilterPatternKind::GitReferenceName),
    ("path", FilterPatternKind::RepositoryFilePath),
    ("workflow", FilterPatternKind::WorkflowName),
];

fn problems_of(text: &str, kind: FilterPatternKind) -> Vec<FilterPatternProblem> {
    match parse_filter_pattern(text, kind) {
        Ok(_) => Vec::new(),
        Err(problems) => problems.into_vec(),
    }
}

fn expect_problems(
    label: &str,
    text: &str,
    problems: &[FilterPatternProblem],
    expected: &[FilterPatternProblemKind],
) {
    let kinds: Vec<FilterPatternProblemKind> =
        problems.iter().map(|problem| problem.kind).collect();
    assert_eq!(kinds, expected, "{label} pattern {text:?}");
}

fn reference_character(
    character: char,
    violation: GitReferenceNameViolation,
) -> FilterPatternProblemKind {
    FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
        character,
        violation,
    }
}

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

fn span_of_column(text: &str, column: usize) -> Span {
    match column.checked_sub(1) {
        None => span(0, u32::try_from(text.len()).unwrap()),
        Some(index) => {
            let (start, character) = text.char_indices().nth(index).unwrap();
            span(
                u32::try_from(start).unwrap(),
                u32::try_from(start + character.len_utf8()).unwrap(),
            )
        }
    }
}

fn parsed(text: &str, kind: FilterPatternKind) -> FilterPattern {
    parse_filter_pattern(text, kind).unwrap_or_else(|problems| {
        panic!("pattern {text:?} caused problems: {problems:?}");
    })
}

fn workflow_pattern(text: &str) -> FilterPattern {
    parsed(text, FilterPatternKind::WorkflowName)
}

fn list_of(texts: &[&str]) -> FilterPatternList {
    texts.iter().map(|text| workflow_pattern(text)).collect()
}

#[test]
fn filterpattern_test_go_accepted_by_every_kind() {
    for input in [
        "a",
        "abc/def",
        "[ab]",
        "[a-z]",
        "[a-zA-Z]",
        "[xA-Zy0-9z]",
        "[xy][A-Z][yz][0-9][zx]",
        "xy[A-Z]yz[0-9]zx",
        "[A-z]",
        "[^x]",
        "[^a-z]+",
        "*",
        "**",
        "*/*",
        "*/**",
        "a?",
        "a+",
        r"\+",
        r"\!",
        r"foo\!bar",
        r"\]",
        "a]",
        "[a-z]+",
        "[a-z]?",
        "*.*.*-**",
        "!a",
        "a!",
        "a!+",
        "a!?",
        "!*",
        "feature/*",
        "feature/**",
        "main",
        "releases/mona-the-octcat",
        "*feature",
        "v2*",
        "v[12].[0-9]+.[0-9]+",
        "a.?.b",
        "a..?",
        "a@?{",
        "**/**/x",
        "@",
        "?",
        "!?",
        "?a",
        "+a",
        "!?a",
        "!+a",
        "?/a",
        "?*",
        "**/",
        "!**/",
        "**/**/",
        "a/**/",
        "x**/y",
        "**//a",
        "**/./a",
    ] {
        for (label, kind) in ALL_KINDS {
            let problems = problems_of(input, kind);
            assert!(
                problems.is_empty(),
                "{label} pattern {input:?} caused {} problems: {problems:?}",
                problems.len()
            );
        }
    }
}

#[test]
fn filterpattern_test_go_accepted_for_paths_and_workflow_names() {
    for input in [
        r"\[\?\*\+\\",
        r"\\",
        r"\++\\?",
        "foo bar",
        "~/foo",
        "foo:bar",
        "foo^bar",
        "*.jsx?",
        "*.js",
        "**.js",
        "docs/*",
        "docs/**",
        "docs/**/*.md",
        "**/docs/**",
        "**/README.md",
        "**/*src/**",
        "*/*-post.md",
        "**/migrate-*.sql",
        "!README.md",
        ".foo.txt",
        "..foo.txt",
        "foo/.bar",
        "foo/...",
        "foo..bar",
        "foo.lock",
        "a/.+/b",
        "a/b?/c",
    ] {
        for kind in [
            FilterPatternKind::RepositoryFilePath,
            FilterPatternKind::WorkflowName,
        ] {
            let problems = problems_of(input, kind);
            assert!(
                problems.is_empty(),
                "pattern {input:?} of kind {kind:?} caused problems: {problems:?}"
            );
        }
    }
}

#[test]
fn filterpattern_test_go_syntax_problems() {
    use FilterPatternProblemKind as K;
    let zero = K::ZeroOrOnceWithoutPrecedingCharacter;
    let more = K::OneOrMoreWithoutPrecedingCharacter;
    let cases: Vec<(&str, &str, Vec<K>)> = vec![
        ("empty", "", vec![K::EmptyPattern]),
        ("nothing after negate", "!", vec![K::NothingAfterNegation]),
        ("? following ?", "a??", vec![zero]),
        // On github.com, a push `paths`, `branches` or `tags` entry of only `+`, and `!+` after
        // `**`, matched no changed file, branch or tag, including the branch and the tag named `+`.
        ("only +", "+", vec![K::PatternOfOnlyPlusMatchesNothing]),
        (
            "negated only +",
            "!+",
            vec![K::PatternOfOnlyPlusMatchesNothing],
        ),
        // On github.com, each push `paths` entry `*?w.txt`, `??w.txt`, `?+w.txt`, `+?w.txt`,
        // `++w.txt`, `*+w.txt`, `w++.txt` and `!+?w.txt` failed every run with a workflow file
        // issue.
        ("? following special character", "*?w.txt", vec![zero]),
        ("? following leading ?", "??w.txt", vec![zero]),
        ("+ following leading ?", "?+w.txt", vec![more]),
        ("? following leading +", "+?w.txt", vec![zero]),
        ("+ following leading +", "++w.txt", vec![more]),
        ("? following negated leading +", "!+?w.txt", vec![zero]),
        ("+ following special character", "*+w.txt", vec![more]),
        ("+ following +", "w++.txt", vec![more]),
        ("+ following **", "**+", vec![more]),
        (
            "newline in pattern",
            indoc! {r#"
                foo
                bar"#},
            vec![K::LineBreakInPattern { character: '\n' }],
        ),
        (
            "newline with \\r in pattern",
            "foo\rbar",
            vec![K::LineBreakInPattern { character: '\r' }],
        ),
        (
            "newline with \\r\\n in pattern",
            concat!("foo\r\n", "bar",),
            vec![K::LineBreakInPattern { character: '\n' }],
        ),
        ("empty match", "[]", vec![K::EmptyCharacterClass]),
        ("empty negated match", "[^]", vec![K::EmptyCharacterClass]),
        (
            "missing ] with empty match",
            "[",
            vec![K::UnterminatedCharacterClass],
        ),
        ("missing ]", "[a", vec![K::UnterminatedCharacterClass]),
        (
            "missing ] with range",
            "[a-c",
            vec![K::UnterminatedCharacterClass],
        ),
        ("missing end of range", "[a-]", vec![K::MissingRangeEnd]),
        (
            "EOF inside range",
            "[a-",
            vec![K::UnterminatedCharacterClass],
        ),
        (
            "invalid range",
            "[b-a]",
            vec![K::ReversedRange {
                first: 'b',
                last: 'a',
            }],
        ),
        (
            "range from digit to letter",
            "[0-Z]",
            vec![K::RangeEndsOfDifferentKinds {
                first: '0',
                last: 'Z',
            }],
        ),
        (
            "range from lower to upper case",
            "[a-Z]",
            vec![K::ReversedRange {
                first: 'a',
                last: 'Z',
            }],
        ),
        (
            "leading dash",
            "[-a]",
            vec![K::InvalidCharacterClassMember { character: '-' }],
        ),
        (
            "underscore and dot",
            "[_.]",
            vec![
                K::InvalidCharacterClassMember { character: '_' },
                K::InvalidCharacterClassMember { character: '.' },
            ],
        ),
        (
            "bang inside match",
            "[!x]",
            vec![K::InvalidCharacterClassMember { character: '!' }],
        ),
        (
            "caret after the first member",
            "[a^]",
            vec![K::InvalidCharacterClassMember { character: '^' }],
        ),
        (
            "backslash inside match",
            r"[a\]]",
            vec![K::InvalidCharacterClassMember { character: '\\' }],
        ),
        (
            "multiple errors",
            indoc! {r#"
                +?[][a-]*+
                [b"#},
            vec![
                zero,
                K::EmptyCharacterClass,
                K::MissingRangeEnd,
                more,
                K::LineBreakInPattern { character: '\n' },
                K::UnterminatedCharacterClass,
            ],
        ),
    ];
    for (label, kind) in ALL_KINDS {
        for (what, input, expected) in &cases {
            expect_problems(
                &format!("{label} {what}"),
                input,
                &problems_of(input, kind),
                expected,
            );
        }
    }
}
#[test]
fn filterpattern_test_go_single_character_class() {
    for (label, kind) in ALL_KINDS {
        let expected: &[FilterPatternProblemKind] = if kind == FilterPatternKind::WorkflowName {
            &[]
        } else {
            &[FilterPatternProblemKind::SingleCharacterClass]
        };
        expect_problems(label, "[x]", &problems_of("[x]", kind), expected);
    }
}
#[test]
fn filterpattern_test_go_git_reference_name_problems() {
    use FilterPatternProblemKind as K;
    use GitReferenceNameViolation as V;
    let forbidden = |character| reference_character(character, V::ForbiddenCharacter);
    let unescapable = reference_character('\\', V::UnescapableBackslash);
    let trailing_slash = reference_character('/', V::TrailingSlashOrDot);
    let trailing_dot = reference_character('.', V::TrailingSlashOrDot);
    let leading_slash = reference_character('/', V::LeadingSlash);
    let cases: Vec<(&str, &str, Vec<K>)> = vec![
        ("start with /", "/foo", vec![leading_slash]),
        ("negated start with /", "!/foo", vec![leading_slash]),
        ("end with /", "foo/", vec![trailing_slash]),
        ("end with .", "foo.", vec![trailing_dot]),
        ("end with repeated .", "foo.+", vec![trailing_dot]),
        ("start with / after leading +", "+/foo", vec![leading_slash]),
        (
            "consecutive slashes",
            "foo//bar",
            vec![reference_character('/', V::ConsecutiveSlashes)],
        ),
        (
            "two dots",
            "foo..bar",
            vec![reference_character('.', V::ConsecutiveDots)],
        ),
        (
            "dot repeated after dot",
            "foo..+bar",
            vec![reference_character('.', V::ConsecutiveDots)],
        ),
        (
            "component starts with dot",
            "foo/.bar",
            vec![reference_character('.', V::ComponentStartsWithDot)],
        ),
        (
            "first component starts with dot",
            ".foo",
            vec![reference_character('.', V::ComponentStartsWithDot)],
        ),
        (
            "component ends with .lock",
            "foo.lock/bar",
            vec![reference_character('.', V::ComponentEndsWithLock)],
        ),
        (
            "last component ends with .lock",
            "*.lock",
            vec![reference_character('.', V::ComponentEndsWithLock)],
        ),
        (
            "at brace",
            "foo@{bar",
            vec![reference_character('{', V::AtBrace)],
        ),
        (
            "delete character",
            "foo\x7fbar",
            vec![reference_character('\x7f', V::ControlCharacter)],
        ),
        (
            "control character",
            "foo\x01bar",
            vec![reference_character('\x01', V::ControlCharacter)],
        ),
        (
            "escaped backslash",
            r"foo\\bar",
            vec![reference_character('\\', V::EscapedBackslash)],
        ),
        (
            "escaped special chars",
            r"\[\?\*",
            vec![forbidden('['), forbidden('?'), forbidden('*')],
        ),
        ("escaped non-special character", r"\d", vec![unescapable]),
        (
            "prohibited characters for ref names",
            " \t~^:",
            vec![
                forbidden(' '),
                forbidden('\t'),
                forbidden('~'),
                forbidden('^'),
                forbidden(':'),
            ],
        ),
        (
            "regular expression string",
            r"/^v\d+\.\d+\.(x|\d+)$/",
            vec![
                leading_slash,
                forbidden('^'),
                unescapable,
                unescapable,
                unescapable,
                unescapable,
                unescapable,
                trailing_slash,
            ],
        ),
        (
            "syntax and ref problems together",
            "/foo[",
            vec![leading_slash, K::UnterminatedCharacterClass],
        ),
    ];
    for (what, input, expected) in &cases {
        expect_problems(
            what,
            input,
            &problems_of(input, FilterPatternKind::GitReferenceName),
            expected,
        );
    }
}
#[test]
fn filterpattern_test_go_repository_file_path_problems() {
    use FilterPatternProblemKind as K;
    let dot = K::DotSegment;
    let space = K::LeadingOrTrailingSpace;
    let cases: Vec<(&str, &str, Vec<K>)> = vec![
        ("leading spaces", "   foo.txt", vec![space]),
        ("trailing spaces", "foo.txt ", vec![space]),
        ("leading and trailing spaces", " foo.txt ", vec![space]),
        ("space after negation", "! foo.txt", vec![space]),
        (
            "trailing newline",
            "foo.txt\n",
            vec![K::LineBreakInPattern { character: '\n' }],
        ),
        ("current directory .", ".", vec![dot]),
        ("parent directory ..", "..", vec![dot]),
        ("current directory . with !", "!.", vec![dot]),
        ("starts with .", "./foo.txt", vec![dot]),
        ("starts with ..", "../foo.txt", vec![dot]),
        ("starts with . and !", "!./foo.txt", vec![dot]),
        ("middle .", "foo/./bar", vec![dot]),
        ("middle ..", "foo/../bar", vec![dot]),
        ("ends with .", "foo/.", vec![dot]),
        ("ends with ..", "foo/..", vec![dot]),
        ("starts with /", "/foo", vec![K::LeadingSlash]),
        (
            "starts with / and has subdirectory",
            "/foo/bar",
            vec![K::LeadingSlash],
        ),
        (
            "starts with / and !",
            "!/foo/**/*test.go",
            vec![K::LeadingSlash],
        ),
        ("starts with / and **", "/**/foo", vec![K::LeadingSlash]),
        (
            "starts with / after leading +",
            "+/foo",
            vec![K::LeadingSlash],
        ),
        (
            "starts with / and ends with /",
            "/foo/",
            vec![K::LeadingSlash, K::TrailingSlash],
        ),
        ("single slash", "/", vec![K::LeadingSlash, K::TrailingSlash]),
        ("ends with /", "docs/", vec![K::TrailingSlash]),
        ("negated ends with /", "!docs/", vec![K::TrailingSlash]),
        (
            "consecutive slashes",
            "foo//bar",
            vec![K::ConsecutiveSlashes],
        ),
        (
            "syntax and path problems together",
            "/foo[",
            vec![K::LeadingSlash, K::UnterminatedCharacterClass],
        ),
    ];
    for (what, input, expected) in &cases {
        expect_problems(
            what,
            input,
            &problems_of(input, FilterPatternKind::RepositoryFilePath),
            expected,
        );
    }
}
#[test]
fn filterpattern_test_go_problem_column_as_span() {
    use FilterPatternKind::{GitReferenceName, RepositoryFilePath};
    for (input, kind, column) in [
        ("", GitReferenceName, 0),
        ("!", GitReferenceName, 1),
        ("+", GitReferenceName, 1),
        ("!+", GitReferenceName, 2),
        ("??", GitReferenceName, 2),
        ("!++", GitReferenceName, 3),
        ("*?", GitReferenceName, 2),
        ("a++", GitReferenceName, 3),
        ("a\n", GitReferenceName, 0),
        ("[]", GitReferenceName, 2),
        ("[0", GitReferenceName, 2),
        ("[0-]", GitReferenceName, 4),
        ("[0-", GitReferenceName, 3),
        ("[b-a]", GitReferenceName, 4),
        ("[x_]", GitReferenceName, 3),
        ("/foo", GitReferenceName, 1),
        ("!/foo", GitReferenceName, 2),
        ("foo/", GitReferenceName, 4),
        ("foo.", GitReferenceName, 4),
        ("foo//bar", GitReferenceName, 5),
        ("foo..bar", GitReferenceName, 5),
        ("a/.b", GitReferenceName, 3),
        ("a.lock", GitReferenceName, 2),
        (r"\[", GitReferenceName, 2),
        (r"a\*", GitReferenceName, 3),
        ("foo bar", GitReferenceName, 4),
        ("/foo", RepositoryFilePath, 1),
        ("!/foo", RepositoryFilePath, 2),
        ("a/./b", RepositoryFilePath, 3),
        ("a//b", RepositoryFilePath, 3),
        ("a/", RepositoryFilePath, 2),
        ("+/a", RepositoryFilePath, 2),
        (" a", RepositoryFilePath, 0),
    ] {
        let problems = problems_of(input, kind);
        assert_eq!(
            problems.len(),
            1,
            "wanted 1 problem from {input:?} but got {problems:?}"
        );
        let expected = if input.is_empty() {
            span(0, 0)
        } else {
            span_of_column(input, column)
        };
        assert_eq!(problems[0].span, expected, "pattern {input:?}");
    }
}

#[test]
fn problem_spans_count_bytes_of_multibyte_characters() {
    let problems = problems_of("é??", FilterPatternKind::WorkflowName);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].span, span(3, 4));
    let problems = problems_of("日本[", FilterPatternKind::WorkflowName);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].span, span(6, 7));
    let problems = problems_of("é\n", FilterPatternKind::WorkflowName);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].span, span(0, 3));
}

#[test]
fn filterpattern_test_go_offending_character_in_first_problem() {
    use FilterPatternProblemKind as K;
    use GitReferenceNameViolation as V;
    for (input, expected) in [
        ("!", K::NothingAfterNegation),
        (r"\d", reference_character('\\', V::UnescapableBackslash)),
        ("\n", K::LineBreakInPattern { character: '\n' }),
        (r"\*", reference_character('*', V::ForbiddenCharacter)),
        (r"a\[b", reference_character('[', V::ForbiddenCharacter)),
        ("a\x7f", reference_character('\x7f', V::ControlCharacter)),
    ] {
        let problems = problems_of(input, FilterPatternKind::GitReferenceName);
        assert_eq!(problems.first().map(|problem| problem.kind), Some(expected));
    }
}
#[test]
fn filterpattern_test_go_matching() {
    for (pattern, value, matches) in [
        ("c[A-z]d.txt", "c_d.txt", true),
        ("g[^x]h.txt", "gyh.txt", true),
        ("g[^x]h.txt", "g^h.txt", true),
        ("g[^x]h.txt", "gxh.txt", false),
        ("7[^a-z]8.txt", "7_8.txt", true),
        ("7[^a-z]8.txt", "7a8.txt", false),
        ("z[x]0.txt", "zx0.txt", true),
        ("k]l.txt", "k]l.txt", true),
        (r"k\]l.txt", "k]l.txt", true),
        ("docs/**", "docs/a/b.md", true),
        ("docs/*", "docs/a/b.md", false),
        ("**/README.md", "README.md", true),
        ("**/README.md", "a/b/README.md", true),
        ("**/**/Build", "Build", true),
        ("**/**/Build", "a/b/Build", true),
        ("a/**/**/b", "a/b", true),
        ("a/**/b", "a/b", true),
        ("a/**/b", "a/x/y/b", true),
        ("a**b", "a/x/b", true),
        ("*.jsx?", "app.js", true),
        ("*.jsx?", "app.jsx", true),
        ("*.jsx?", "app.jsxx", false),
        ("v[12].[0-9]+.[0-9]+", "v1.10.3", true),
        ("v[12].[0-9]+.[0-9]+", "v3.1.0", false),
        ("a.b", "axb", false),
        ("(a|b)", "(a|b)", true),
        ("!docs/**", "docs/a.md", true),
    ] {
        assert_eq!(
            workflow_pattern(pattern).matches(value),
            matches,
            "pattern {pattern:?} matching {value:?}"
        );
    }
}

#[test]
fn names_pattern_test_go_matching_from_missing_pattern_table() {
    for (pattern, value, matches) in [
        ("Build*", "Build CI", true),
        ("Build*", "Build", true),
        ("Build*", "build CI", false),
        ("Build*", "Build/CI", false),
        ("Build**", "Build/CI", true),
        ("Build/**/CI", "Build/CI", true),
        ("Build/**/CI", "Build/Linux/CI", true),
        ("**/CI", "CI", true),
        ("Builds?", "Build", true),
        ("Builds?", "Builds", true),
        ("Builds?", "Buildss", false),
        ("Builds+", "Buildss", true),
        ("Builds+", "Build", false),
        ("Build [CL]I", "Build CI", true),
        ("Build [0-9]+", "Build 123", true),
        ("Build [A-Z]+", "Build CI", true),
        ("Build [a-z]+", "Build ci", true),
        ("Build [0-9A-Za-z]+", "Build CI12x", true),
        ("Build [0-9]+", "Build x", false),
        (r"Build C\+\+", "Build C++", true),
        (r"Build \*", "Build *", true),
        (r"Build \*", "Build CI", false),
        (r"Build \?", "Build ?", true),
        (r"Build \[CI]", "Build [CI]", true),
        (r"Build \]", "Build ]", true),
        (r"\[Build\]", "[Build]", true),
        (r"\[Build\]", "Build", false),
        (r"\!Build", "!Build", true),
        (r"\!Build", "Build", false),
        (r"Build\\CI", r"Build\CI", true),
        ("Build (CI).{x}|^$!", "Build (CI).{x}|^$!", true),
        ("Build.1", "Buildx1", false),
        ("Build!", "Build!", true),
        ("Build [^x]", "Build", false),
        ("Build [^x]", "Build y", true),
        ("Build [A-z]", "Build _", true),
        ("**/**/Build", "Build", true),
        ("?Build", "Build", true),
        ("?Build", "Pre Build", true),
        ("?Build", "Build CI", false),
        ("+Build", "Build", true),
        ("+Build", "Pre Build", false),
        ("Build/**/CI", "Build/xCI", true),
        ("Build", "Build CI", false),
        ("Build*", "Pre Build CI", false),
    ] {
        assert_eq!(
            workflow_pattern(pattern).matches(value),
            matches,
            "pattern {pattern:?} matching {value:?}"
        );
    }
}

#[test]
fn names_pattern_test_go_invalid_workflow_name_patterns() {
    for pattern in [
        "Build [",
        "Build [z-a]",
        "Build [a-]",
        "Build [-a]",
        "Build [0-z]",
        "Build [a-Z]",
        "Build++",
        "??Build",
        "",
        indoc! {r#"
            Build
            CI"#},
        "Build\rCI",
        concat!("Build\r\n", "CI",),
        indoc! {r#"
            !Build
            CI"#},
        indoc! {r#"
        Build\
        CI"#},
    ] {
        assert!(
            !problems_of(pattern, FilterPatternKind::WorkflowName).is_empty(),
            "pattern {pattern:?} was accepted"
        );
    }
}

#[test]
fn workflow_run_glob_test_go_workflow_name_patterns() {
    for (pattern, valid) in [
        ("Build [", false),
        ("??Build", false),
        ("?Build", true),
        ("+Build", true),
        ("Build [z-a]", false),
        ("Build [A-z]", true),
        ("Build [ab_]", false),
        ("!Build [", false),
        ("Build*", true),
        ("Missing*", true),
        ("Build [a]", true),
        ("Build: CI", true),
        (" Build ", true),
        ("./Build", true),
        (r"\[Build\]", true),
    ] {
        assert_eq!(
            problems_of(pattern, FilterPatternKind::WorkflowName).is_empty(),
            valid,
            "pattern {pattern:?}"
        );
    }
}

/// On github.com, a push that changed only the file `value`, a push that created only the branch or
/// tag `value`, or a completed run of the workflow named `value` started the workflow filtered by
/// `pattern` exactly when `matches` is true, and for a negated `pattern` listed after `**` skipped
/// it exactly then.
#[test]
fn filterpattern_test_go_matching_observed_on_github() {
    use FilterPatternKind::{GitReferenceName, RepositoryFilePath, WorkflowName};
    for (kind, pattern, value, matches) in [
        (RepositoryFilePath, "?w.txt", "w.txt", true),
        (RepositoryFilePath, "?w.txt", "vw.txt", true),
        (RepositoryFilePath, "?w.txt", "?w.txt", true),
        (RepositoryFilePath, "?w.txt", "xyw.txt", true),
        (RepositoryFilePath, "?w.txt", "d/w.txt", true),
        (RepositoryFilePath, "?w.txt", "wx.txt", false),
        (RepositoryFilePath, "?w.txt", "w.txtx", false),
        (RepositoryFilePath, "!?w.txt", "w.txt", true),
        (RepositoryFilePath, "!?w.txt", "xw.txt", true),
        (RepositoryFilePath, "!?w.txt", "z.txt", false),
        (RepositoryFilePath, "+w.txt", "w.txt", true),
        (RepositoryFilePath, "+w.txt", "xw.txt", false),
        (RepositoryFilePath, "!+w.txt", "w.txt", true),
        (RepositoryFilePath, "!+w.txt", "xw.txt", false),
        (RepositoryFilePath, "**/", "w.txt", true),
        (RepositoryFilePath, "**/", "d/w.txt", true),
        (RepositoryFilePath, "docs/**/", "docs/a.md", true),
        (RepositoryFilePath, "docs/**/", "docs/sub/b.md", true),
        (RepositoryFilePath, "docs/**/", "d/w.txt", false),
        (RepositoryFilePath, "**/**/Build.txt", "Build.txt", true),
        (RepositoryFilePath, "**/**/Build.txt", "d/Build.txt", true),
        (RepositoryFilePath, "**/R.md", "R.md", true),
        (RepositoryFilePath, "**/R.md", "xR.md", true),
        (RepositoryFilePath, "**/R.md", "d/R.md", true),
        (RepositoryFilePath, "**/R.md", "d/xR.md", true),
        (RepositoryFilePath, "a/**/b.txt", "a/b.txt", true),
        (RepositoryFilePath, "a/**/b.txt", "a/xb.txt", true),
        (RepositoryFilePath, "a/**/b.txt", "a/c/b.txt", true),
        (RepositoryFilePath, "a/**/b.txt", "ab.txt", false),
        (RepositoryFilePath, "x**/y.txt", "xy.txt", true),
        (RepositoryFilePath, "x**/y.txt", "xzy.txt", true),
        (RepositoryFilePath, "x**/y.txt", "x/y.txt", true),
        (RepositoryFilePath, "x**/y.txt", "xz/y.txt", true),
        (RepositoryFilePath, "x**/y.txt", "xz/q/y.txt", true),
        (RepositoryFilePath, "**//a.txt", "d/a.txt", true),
        (RepositoryFilePath, "**//a.txt", "x./a.txt", true),
        (RepositoryFilePath, "**//a.txt", "a.txt", false),
        (RepositoryFilePath, "**//a.txt", "xa.txt", false),
        (RepositoryFilePath, "**//a.txt", "d/xa.txt", false),
        (RepositoryFilePath, "**/./a.txt", "x./a.txt", true),
        (RepositoryFilePath, "**/./a.txt", "d/a.txt", false),
        (RepositoryFilePath, "**/./a.txt", "a.txt", false),
        (RepositoryFilePath, "?", "w.txt", true),
        (RepositoryFilePath, "?", "d/xa.txt", true),
        (RepositoryFilePath, "!?", "z.txt", true),
        (RepositoryFilePath, "!?", "x./a.txt", true),
        (RepositoryFilePath, "?*", "z.txt", true),
        (RepositoryFilePath, "?*", "d/xa.txt", true),
        (RepositoryFilePath, "?/a.txt", "d/a.txt", true),
        (RepositoryFilePath, "?/a.txt", "x./a.txt", true),
        (RepositoryFilePath, "?/a.txt", "a.txt", false),
        (RepositoryFilePath, "?/a.txt", "xa.txt", false),
        (RepositoryFilePath, "?/a.txt", "d/xa.txt", false),
        (GitReferenceName, "?q-target", "q-target", true),
        (GitReferenceName, "?q-target", "xx-q-target", true),
        (GitReferenceName, "?q-target", "a/q-target", true),
        (GitReferenceName, "+q-target", "q-target", true),
        (GitReferenceName, "+q-target", "yy-q-target", false),
        (GitReferenceName, "**/", "master", true),
        (GitReferenceName, "**/", "@", true),
        (GitReferenceName, "**/", "feature/x", true),
        (GitReferenceName, "feature/**/", "feature/x", true),
        (GitReferenceName, "?v1", "v1", true),
        (GitReferenceName, "?v1", "xv1", true),
        (GitReferenceName, "+v1", "v1", true),
        (GitReferenceName, "+v1", "xv1", false),
        (WorkflowName, "?Build", "Build", true),
        (WorkflowName, "?Build", "Pre Build", true),
        (WorkflowName, "+Build", "Build", true),
        (WorkflowName, "+Build", "Pre Build", false),
    ] {
        assert_eq!(
            parsed(pattern, kind).matches(value),
            matches,
            "pattern {pattern:?} of kind {kind:?} matching {value:?}"
        );
    }
}

#[test]
fn workflow_testdata_ok_filters_with_leading_repetition_and_trailing_globstar_slash() {
    use FilterPatternKind::{GitReferenceName, RepositoryFilePath, WorkflowName};
    for (kind, pattern) in [
        (GitReferenceName, "?q-target"),
        (GitReferenceName, "+q-target"),
        (GitReferenceName, "feature/**/"),
        (GitReferenceName, "**/"),
        (GitReferenceName, "?v1"),
        (GitReferenceName, "?main"),
        (RepositoryFilePath, "?w.txt"),
        (RepositoryFilePath, "+w.txt"),
        (RepositoryFilePath, "**/"),
        (RepositoryFilePath, "docs/**/"),
        (RepositoryFilePath, "x**/y.txt"),
        (RepositoryFilePath, "!?w.txt"),
        (RepositoryFilePath, "!+w.txt"),
        (WorkflowName, "?Build"),
        (WorkflowName, "+Build"),
    ] {
        let problems = problems_of(pattern, kind);
        assert!(
            problems.is_empty(),
            "pattern {pattern:?} of kind {kind:?} caused problems: {problems:?}"
        );
    }
}

#[test]
fn filterpattern_test_go_negation() {
    for (pattern, polarity) in [
        ("!docs/**", FilterPatternPolarity::Exclusion),
        (r"\!docs", FilterPatternPolarity::Inclusion),
        ("docs!", FilterPatternPolarity::Inclusion),
    ] {
        assert_eq!(
            parsed(pattern, FilterPatternKind::RepositoryFilePath).polarity(),
            polarity,
            "pattern {pattern:?}"
        );
    }
}

#[test]
fn names_pattern_test_go_ordered_selection() {
    for (patterns, name, selected) in [
        (vec!["Build*", "!Build docs"], "Build docs", false),
        (vec!["Build*", "!Build docs"], "Build CI", true),
        (
            vec!["Build*", "!Build docs", "!Build CI"],
            "Build docs",
            false,
        ),
        (
            vec!["Build*", "!Build docs", "!Build CI"],
            "Build CI",
            false,
        ),
        (
            vec!["Build*", "!Build docs", "Build docs"],
            "Build docs",
            true,
        ),
        (vec!["!Build docs", "Build*"], "Build docs", true),
        (vec![r"\!Build*", r"!\!Build docs"], "!Build docs", false),
        (vec!["Build**", "!Build/**"], "Build/docs", false),
        (vec!["Build*", "!build docs"], "Build docs", true),
        (vec!["!Build docs"], "Build docs", false),
        (vec!["Missing*", "!Build docs"], "Build docs", false),
        (vec![], "Build docs", false),
    ] {
        assert_eq!(
            list_of(&patterns).selects(name),
            selected,
            "{patterns:?} against {name:?}"
        );
    }
}

#[test]
fn workflow_run_ordered_filters_test_go_selection() {
    for (producer, patterns, selected) in [
        ("Build docs", vec!["Build*", "!Build docs"], false),
        (
            "Build docs",
            vec!["Build*", "!Build docs", "Build docs"],
            true,
        ),
        ("Build docs", vec!["!Build docs", "Build*"], true),
        ("Build docs", vec!["Build*", "!Build CI"], true),
        ("!Build docs", vec![r"\!Build*", r"!\!Build docs"], false),
        (
            "!Build docs",
            vec![r"\!Build*", r"!\!Build docs", r"\!Build docs"],
            true,
        ),
    ] {
        assert_eq!(
            list_of(&patterns).selects(producer),
            selected,
            "{patterns:?} against {producer:?}"
        );
    }
}

#[test]
fn workflow_run_glob_contract_test_go_requires_positive_pattern() {
    for (patterns, has_positive) in [
        (vec!["!Build"], false),
        (vec!["!Build", "!Test*"], false),
        (vec!["Build", "!Test*"], true),
        (vec!["Build*", "!Build docs"], true),
        (vec![r"\!Build"], true),
    ] {
        assert_eq!(
            list_of(&patterns).contains_inclusion(),
            has_positive,
            "{patterns:?}"
        );
    }
}

#[test]
fn github_documentation_filter_pattern_cheat_sheet_matching() {
    for (pattern, value, matches) in [
        ("feature/*", "feature/my-branch", true),
        ("feature/*", "feature/beta-a/my-branch", false),
        ("feature/**", "feature/beta-a/my-branch", true),
        ("*", "main", true),
        ("*", "releases/mona", false),
        ("**", "all/the/branches", true),
        ("*feature", "mona-feature", true),
        ("*feature", "mona/feature", false),
        ("v2*", "v2", true),
        ("v2*", "v2.0", true),
        ("v2*", "v3", false),
        ("v[12].[0-9]+.[0-9]+", "v1.10.1", true),
        ("v[12].[0-9]+.[0-9]+", "v2.0.0", true),
        ("a?", "", true),
        ("a?", "aa", false),
        ("a?", "a", true),
        ("a?b", "b", true),
        ("a?b", "aab", false),
        ("a+b", "b", false),
        ("a+b", "aaab", true),
        ("[a-c]?x", "x", true),
        ("[a-c]?x", "bx", true),
        ("[a-c]?x", "bbx", false),
        ("[a-c]+x", "x", false),
        ("[a-c]+x", "abcx", true),
        ("[^a-c]x", "dx", true),
        ("[^a-c]x", "bx", false),
        (
            "**/docs",
            indoc! {r#"
            a
            b/docs"#},
            true,
        ),
        (
            "a**b",
            indoc! {r#"
            a
            b"#},
            true,
        ),
    ] {
        assert_eq!(
            workflow_pattern(pattern).matches(value),
            matches,
            "pattern {pattern:?} matching {value:?}"
        );
    }
}

#[test]
fn selection_ignores_exclusions_until_something_was_included() {
    let only_exclusions = list_of(&["!a", "!b"]);
    assert!(!only_exclusions.selects("c"));
    assert!(!FilterPatternList::default().selects("c"));
    assert!(!FilterPatternList::default().contains_inclusion());
    assert_eq!(only_exclusions.patterns().len(), 2);
}

#[test]
fn parsed_patterns_expose_their_syntax_tree() {
    let pattern = parsed("!a\\*[^b-c]+**//", FilterPatternKind::WorkflowName);
    assert_eq!(pattern.polarity(), FilterPatternPolarity::Exclusion);
    assert_eq!(
        pattern.elements(),
        [
            PatternElement::Literal(RepeatedAtom {
                atom: LiteralCharacter {
                    character: 'a',
                    escaped: false
                },
                repetition: Repetition::ExactlyOnce,
            }),
            PatternElement::Literal(RepeatedAtom {
                atom: LiteralCharacter {
                    character: '*',
                    escaped: true
                },
                repetition: Repetition::ExactlyOnce,
            }),
            PatternElement::Class(RepeatedAtom {
                atom: CharacterClass {
                    negated: true,
                    members: vec![CharacterRange {
                        first: 'b',
                        last: 'c'
                    }],
                },
                repetition: Repetition::OneOrMore,
            }),
            PatternElement::AnyCharacterWildcard,
            PatternElement::Literal(RepeatedAtom {
                atom: LiteralCharacter {
                    character: '/',
                    escaped: false
                },
                repetition: Repetition::ExactlyOnce,
            }),
        ]
    );
    assert_eq!(
        parsed("**/x", FilterPatternKind::WorkflowName).elements()[0],
        PatternElement::AnyCharacterWildcard
    );
    assert_eq!(
        parsed("?x", FilterPatternKind::WorkflowName).elements()[0],
        PatternElement::AnyCharacterWildcard
    );
    assert_eq!(
        parsed("+x", FilterPatternKind::WorkflowName).elements(),
        [PatternElement::Literal(RepeatedAtom {
            atom: LiteralCharacter {
                character: 'x',
                escaped: false
            },
            repetition: Repetition::ExactlyOnce,
        })]
    );
    assert_eq!(
        parsed("*", FilterPatternKind::WorkflowName).elements(),
        [PatternElement::SingleSegmentWildcard]
    );
}

#[test]
fn trailing_backslash_is_a_literal_backslash() {
    let pattern = parsed("a\\", FilterPatternKind::WorkflowName);
    assert!(pattern.matches("a\\"));
    assert!(!pattern.matches("a"));
    expect_problems(
        "ref",
        "a\\",
        &problems_of("a\\", FilterPatternKind::GitReferenceName),
        &[reference_character(
            '\\',
            GitReferenceNameViolation::UnescapableBackslash,
        )],
    );
    assert!(problems_of("a\\", FilterPatternKind::RepositoryFilePath).is_empty());
}

#[test]
fn problems_are_ordered_by_position() {
    let problems = parse_filter_pattern("*+?", FilterPatternKind::WorkflowName).unwrap_err();
    assert_eq!(problems.first().span, span(1, 2));
    let spans: Vec<Span> = problems.iter().map(|problem| problem.span).collect();
    assert_eq!(spans, [span(1, 2), span(2, 3)]);
    let by_reference: Vec<Span> = (&problems)
        .into_iter()
        .map(|problem| problem.span)
        .collect();
    assert_eq!(by_reference, spans);
    let owned: Vec<FilterPatternProblem> = problems.into_iter().collect();
    assert_eq!(owned.len(), 2);
    assert_eq!(
        owned[0].kind,
        FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter
    );
    assert_eq!(
        owned[1].kind,
        FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter
    );
}
#[test]
fn glob_fuzz_test_go_seed_and_hostile_inputs_keep_invariants() {
    let inputs = [
        "main",
        "releases/**",
        "v[0-9]+.*",
        "**/*.go",
        "!docs/**",
        "src/[abc]/?.ts",
        "Build*",
        "!Build [^a-z]+",
        r"\[Build\]",
        "",
        "!",
        "[",
        "[^",
        "[a-",
        "\r",
        "\r\r\n",
        "é[ab",
        "日本/**/語",
        "\u{1f600}+",
        "a\x7f\u{a0}",
        "**/**/**",
        "a\\",
    ];
    for input in inputs {
        for (_, kind) in ALL_KINDS {
            match parse_filter_pattern(input, kind) {
                Ok(pattern) => {
                    pattern.matches(input);
                }
                Err(problems) => {
                    for problem in &problems {
                        let start = problem.span.start().to_usize();
                        let end = problem.span.end().to_usize();
                        assert!(end <= input.len(), "{input:?}: {problem:?}");
                        assert!(input.is_char_boundary(start), "{input:?}: {problem:?}");
                        assert!(input.is_char_boundary(end), "{input:?}: {problem:?}");
                    }
                }
            }
        }
    }
}
