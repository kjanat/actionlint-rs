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

fn problem_kinds_of(text: &str, kind: FilterPatternKind) -> Vec<FilterPatternProblemKind> {
    problems_of(text, kind)
        .iter()
        .map(|problem| problem.kind)
        .collect()
}

fn expect_problems(
    label: &str,
    text: &str,
    problems: &[FilterPatternProblem],
    expected: &[FilterPatternProblemKind],
) {
    let kinds: Vec<FilterPatternProblemKind> =
        problems.iter().map(|problem| problem.kind).collect();
    similar_asserts::assert_eq!(actual: kinds, expected: expected, "{label} pattern {text:?}");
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
fn a_problem_kind_tells_whether_the_pattern_breaks_the_filter_pattern_syntax() {
    use FilterPatternProblemKind as K;
    for (kind, expected) in [
        (K::ZeroOrOnceWithoutPrecedingCharacter, true),
        (K::OneOrMoreWithoutPrecedingCharacter, true),
        (K::EmptyCharacterClass, true),
        (K::UnterminatedCharacterClass, true),
        (K::InvalidCharacterClassMember { character: '_' }, true),
        (K::MissingRangeEnd, true),
        (
            K::RangeEndsOfDifferentKinds {
                first: 'a',
                last: '9',
            },
            true,
        ),
        (
            K::ReversedRange {
                first: '9',
                last: '1',
            },
            true,
        ),
        (K::EmptyPattern, false),
        (K::NothingAfterNegation, false),
        (K::PatternOfOnlyPlusMatchesNothing, false),
        (K::LineBreakInPattern { character: '\n' }, false),
        (K::SingleCharacterClass, false),
        (
            reference_character('.', GitReferenceNameViolation::ConsecutiveDots),
            false,
        ),
        (K::LeadingOrTrailingSpace, false),
        (K::DotSegment, false),
        (K::LeadingSlash, false),
        (K::ConsecutiveSlashes, false),
        (K::TrailingSlash, false),
    ] {
        similar_asserts::assert_eq!(
            actual: kind.breaks_the_filter_pattern_syntax(),
            expected: expected,
            "{kind:?}"
        );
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
fn filterpattern_test_go_problem_span_by_the_text_before_and_under_it() {
    use FilterPatternKind::{GitReferenceName, RepositoryFilePath};
    for (input, kind, text_before_and_under_the_span) in [
        ("", GitReferenceName, ("", "")),
        ("!", GitReferenceName, ("", "!")),
        ("+", GitReferenceName, ("", "+")),
        ("!+", GitReferenceName, ("!", "+")),
        ("??", GitReferenceName, ("?", "?")),
        ("!++", GitReferenceName, ("!+", "+")),
        ("*?", GitReferenceName, ("*", "?")),
        ("a++", GitReferenceName, ("a+", "+")),
        ("a\n", GitReferenceName, ("", "a\n")),
        ("[]", GitReferenceName, ("[", "]")),
        ("[0", GitReferenceName, ("[", "0")),
        ("[0-]", GitReferenceName, ("[0-", "]")),
        ("[0-", GitReferenceName, ("[0", "-")),
        ("[b-a]", GitReferenceName, ("[b-", "a")),
        ("[x_]", GitReferenceName, ("[x", "_")),
        ("/foo", GitReferenceName, ("", "/")),
        ("!/foo", GitReferenceName, ("!", "/")),
        ("foo/", GitReferenceName, ("foo", "/")),
        ("foo.", GitReferenceName, ("foo", ".")),
        ("foo//bar", GitReferenceName, ("foo/", "/")),
        ("foo..bar", GitReferenceName, ("foo.", ".")),
        ("a/.b", GitReferenceName, ("a/", ".")),
        ("a.lock", GitReferenceName, ("a", ".")),
        (r"\[", GitReferenceName, (r"\", "[")),
        (r"a\*", GitReferenceName, (r"a\", "*")),
        ("foo bar", GitReferenceName, ("foo", " ")),
        ("/foo", RepositoryFilePath, ("", "/")),
        ("!/foo", RepositoryFilePath, ("!", "/")),
        ("a/./b", RepositoryFilePath, ("a/", ".")),
        ("a//b", RepositoryFilePath, ("a/", "/")),
        ("a/", RepositoryFilePath, ("a", "/")),
        ("+/a", RepositoryFilePath, ("+", "/")),
        (" a", RepositoryFilePath, ("", " a")),
    ] {
        let spans: Vec<(&str, &str)> = problems_of(input, kind)
            .iter()
            .map(|problem| {
                let (start, end) = (
                    problem.span.start().to_usize(),
                    problem.span.end().to_usize(),
                );
                (&input[..start], &input[start..end])
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: spans,
            expected: [text_before_and_under_the_span],
            "pattern {input:?}"
        );
    }
}

#[test]
fn problem_spans_count_bytes_of_multibyte_characters() {
    let problems = problems_of("é??", FilterPatternKind::WorkflowName);
    similar_asserts::assert_eq!(actual: problems.len(), expected: 1);
    similar_asserts::assert_eq!(actual: problems[0].span, expected: span(3, 4));
    let problems = problems_of("日本[", FilterPatternKind::WorkflowName);
    similar_asserts::assert_eq!(actual: problems.len(), expected: 1);
    similar_asserts::assert_eq!(actual: problems[0].span, expected: span(6, 7));
    let problems = problems_of("é\n", FilterPatternKind::WorkflowName);
    similar_asserts::assert_eq!(actual: problems.len(), expected: 1);
    similar_asserts::assert_eq!(actual: problems[0].span, expected: span(0, 3));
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
        similar_asserts::assert_eq!(actual: problems.first().map(|problem| problem.kind), expected: Some(expected));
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
        similar_asserts::assert_eq!(
            actual: workflow_pattern(pattern).matches(value),
            expected: matches,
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
        similar_asserts::assert_eq!(
            actual: workflow_pattern(pattern).matches(value),
            expected: matches,
            "pattern {pattern:?} matching {value:?}"
        );
    }
}

#[test]
fn names_pattern_test_go_invalid_workflow_name_patterns() {
    use FilterPatternProblemKind as K;
    for (pattern, expected) in [
        ("Build [", K::UnterminatedCharacterClass),
        (
            "Build [z-a]",
            K::ReversedRange {
                first: 'z',
                last: 'a',
            },
        ),
        ("Build [a-]", K::MissingRangeEnd),
        (
            "Build [-a]",
            K::InvalidCharacterClassMember { character: '-' },
        ),
        (
            "Build [0-z]",
            K::RangeEndsOfDifferentKinds {
                first: '0',
                last: 'z',
            },
        ),
        (
            "Build [a-Z]",
            K::ReversedRange {
                first: 'a',
                last: 'Z',
            },
        ),
        ("Build++", K::OneOrMoreWithoutPrecedingCharacter),
        ("??Build", K::ZeroOrOnceWithoutPrecedingCharacter),
        ("", K::EmptyPattern),
        (
            indoc! {r#"
                Build
                CI"#},
            K::LineBreakInPattern { character: '\n' },
        ),
        ("Build\rCI", K::LineBreakInPattern { character: '\r' }),
        (
            concat!("Build\r\n", "CI",),
            K::LineBreakInPattern { character: '\n' },
        ),
        (
            indoc! {r#"
                !Build
                CI"#},
            K::LineBreakInPattern { character: '\n' },
        ),
        (
            indoc! {r#"
                Build\
                CI"#},
            K::LineBreakInPattern { character: '\n' },
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: problem_kinds_of(pattern, FilterPatternKind::WorkflowName),
            expected: [expected],
            "pattern {pattern:?}"
        );
    }
}

#[test]
fn workflow_run_glob_test_go_workflow_name_patterns() {
    use FilterPatternProblemKind as K;
    let valid: &[K] = &[];
    for (pattern, expected) in [
        ("Build [", &[K::UnterminatedCharacterClass][..]),
        ("??Build", &[K::ZeroOrOnceWithoutPrecedingCharacter]),
        ("?Build", valid),
        ("+Build", valid),
        (
            "Build [z-a]",
            &[K::ReversedRange {
                first: 'z',
                last: 'a',
            }],
        ),
        ("Build [A-z]", valid),
        (
            "Build [ab_]",
            &[K::InvalidCharacterClassMember { character: '_' }],
        ),
        ("!Build [", &[K::UnterminatedCharacterClass]),
        ("Build*", valid),
        ("Missing*", valid),
        ("Build [a]", valid),
        ("Build: CI", valid),
        (" Build ", valid),
        ("./Build", valid),
        (r"\[Build\]", valid),
    ] {
        similar_asserts::assert_eq!(
            actual: problem_kinds_of(pattern, FilterPatternKind::WorkflowName),
            expected: expected,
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
        similar_asserts::assert_eq!(
            actual: parsed(pattern, kind).matches(value),
            expected: matches,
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
        similar_asserts::assert_eq!(
            actual: parsed(pattern, FilterPatternKind::RepositoryFilePath).polarity(),
            expected: polarity,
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
        similar_asserts::assert_eq!(
            actual: list_of(&patterns).selects(name),
            expected: selected,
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
        similar_asserts::assert_eq!(
            actual: list_of(&patterns).selects(producer),
            expected: selected,
            "{patterns:?} against {producer:?}"
        );
    }
}

#[test]
fn workflow_run_glob_requires_positive_pattern() {
    for (patterns, has_positive) in [
        (vec!["!Build"], false),
        (vec!["!Build", "!Test*"], false),
        (vec!["Build", "!Test*"], true),
        (vec!["Build*", "!Build docs"], true),
        (vec![r"\!Build"], true),
    ] {
        similar_asserts::assert_eq!(
            actual: list_of(&patterns).contains_inclusion(),
            expected: has_positive,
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
        similar_asserts::assert_eq!(
            actual: workflow_pattern(pattern).matches(value),
            expected: matches,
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
    similar_asserts::assert_eq!(actual: only_exclusions.patterns().len(), expected: 2);
}

#[test]
fn parsed_patterns_expose_their_syntax_tree() {
    let pattern = parsed("!a\\*[^b-c]+**//", FilterPatternKind::WorkflowName);
    similar_asserts::assert_eq!(actual: pattern.polarity(), expected: FilterPatternPolarity::Exclusion);
    similar_asserts::assert_eq!(
        actual: pattern.elements(),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: parsed("**/x", FilterPatternKind::WorkflowName).elements()[0],
        expected: PatternElement::AnyCharacterWildcard
    );
    similar_asserts::assert_eq!(
        actual: parsed("?x", FilterPatternKind::WorkflowName).elements()[0],
        expected: PatternElement::AnyCharacterWildcard
    );
    similar_asserts::assert_eq!(
        actual: parsed("+x", FilterPatternKind::WorkflowName).elements(),
        expected: [PatternElement::Literal(RepeatedAtom {
            atom: LiteralCharacter {
                character: 'x',
                escaped: false
            },
            repetition: Repetition::ExactlyOnce,
        })]
    );
    similar_asserts::assert_eq!(
        actual: parsed("*", FilterPatternKind::WorkflowName).elements(),
        expected: [PatternElement::SingleSegmentWildcard]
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
    similar_asserts::assert_eq!(actual: problems.first().span, expected: span(1, 2));
    let spans: Vec<Span> = problems.iter().map(|problem| problem.span).collect();
    similar_asserts::assert_eq!(actual: spans, expected: [span(1, 2), span(2, 3)]);
    let by_reference: Vec<Span> = (&problems)
        .into_iter()
        .map(|problem| problem.span)
        .collect();
    similar_asserts::assert_eq!(actual: by_reference, expected: spans);
    let owned: Vec<FilterPatternProblem> = problems.into_iter().collect();
    similar_asserts::assert_eq!(actual: owned.len(), expected: 2);
    similar_asserts::assert_eq!(
        actual: owned[0].kind,
        expected: FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter
    );
    similar_asserts::assert_eq!(
        actual: owned[1].kind,
        expected: FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter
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

/// GitHub loads a workflow with this push filter, and a push to `probe/backslash-before-letter-a`
/// starts no run of it. A control workflow of the same push ran.
///
/// ```yaml
/// on:
///   push:
///     branches: ['probe/backslash-before-letter-\a']
/// ```
#[test]
fn a_backslash_before_a_letter_is_a_literal_backslash_that_no_branch_name_holds() {
    let pattern = r"probe/backslash-before-letter-\a";
    similar_asserts::assert_eq!(
        actual: (
            problem_kinds_of(pattern, FilterPatternKind::GitReferenceName),
            parsed(pattern, FilterPatternKind::WorkflowName)
                .matches("probe/backslash-before-letter-a"),
        ),
        expected: (
            vec![reference_character(
                '\\',
                GitReferenceNameViolation::UnescapableBackslash
            )],
            false,
        ),
    );
}
