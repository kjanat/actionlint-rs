use crate::first_slice_compatibility::{COVERAGE, UNSUPPORTED, check_expression, expression_end};

#[test]
fn coverage_lists_stay_available_to_callers() {
    assert!(COVERAGE.contains(&"UTF-8 byte offsets"));
    assert!(UNSUPPORTED.contains(&"configuration variable and secret declarations"));
}

#[test]
fn parses_representative_syntax() {
    for source in [
        " github.event.pull_request.labels.*.name }}",
        " !success() || contains(github.event.labels.*.name, 'ready') && 1 < 2 }}",
        " fromJSON('[1,2]')[0] == 0x1f }}",
        " format('a''b {0}', (env.NAME || github.ref)) }}",
        " null == false || -1.2e+3 < 0.01 }}",
        " GITHUB.EVENT[env.KEY].name }}",
        " case(true, 'a', false, 'b', 'default') }}",
    ] {
        assert_eq!(check_expression(source), [], "{source}");
    }
}

#[test]
fn quoted_delimiters_are_part_of_the_string() {
    for source in [
        " '}}' }} trailing",
        " 'a''}}b' }} trailing",
        " contains('x}}y', '}}') }} trailing",
    ] {
        let end = expression_end(source).unwrap();
        assert_eq!(&source[end..], " trailing");
        assert_eq!(check_expression(source), []);
    }
    assert_eq!(expression_end(" 'unterminated }}"), None);
    assert_eq!(expression_end(" github.ref "), None);
    assert_eq!(expression_end(" 'é🙂}}' }}"), Some(" 'é🙂}}' }}".len()));
}

#[test]
fn unknown_names_and_keyword_case_are_checked() {
    let errors = check_expression(" GITHUB.ref && TRUE || nonexistent }}");
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].offset, 15);
    assert!(
        errors[0]
            .message
            .starts_with("undefined variable \"TRUE\".")
    );
    assert!(
        errors[1]
            .message
            .starts_with("undefined variable \"nonexistent\".")
    );
    let errors = check_expression(" unknown(also_unknown) }}");
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0]
            .message
            .starts_with("undefined function \"unknown\".")
    );
}

#[test]
fn argument_count_errors_include_every_overload() {
    assert_eq!(check_expression(" contains() }}").len(), 2);
    let errors = check_expression(" format('no placeholders') }}");
    assert_eq!(
        errors[0].message,
        "number of arguments is wrong. function \"format(string, any...) -> string\" takes at least 2 parameters but 1 arguments are given"
    );
    assert_eq!(check_expression(" join(fromJSON('[]')) }}"), []);
    assert_eq!(check_expression(" SUCCESS() }}"), []);
    assert!(
        check_expression(" hashFiles() }}")[0]
            .message
            .contains("at least 1")
    );
    assert!(
        check_expression(" case(true, 1, false, 2) }}")[0]
            .message
            .contains("odd number")
    );
}

#[test]
fn argument_errors_follow_the_errors_inside_the_arguments() {
    let errors = check_expression(" toJSON(missing, other) }}");
    assert_eq!(errors.len(), 3);
    assert_eq!(errors[0].offset, 8);
    assert_eq!(errors[1].offset, 17);
    assert_eq!(errors[2].offset, 1);
    assert!(
        errors[2]
            .message
            .contains("\"toJSON(any) -> string\" takes 1 parameters but 2")
    );
}

#[test]
fn syntax_errors_preserve_reference_messages() {
    let cases = [
        (
            " }}",
            "unexpected end of input while parsing variable access, function call, null, bool, int, float or string. expecting \"IDENT\", \"(\", \"INTEGER\", \"FLOAT\", \"STRING\"",
        ),
        (
            " github. }}",
            "unexpected end of input while parsing object property dereference like 'a.b' or array element dereference like 'a.*'. expecting \"IDENT\", \"*\"",
        ),
        (
            " github[0) }}",
            "unexpected token \")\" while parsing closing bracket ']' for index access. expecting \"]\"",
        ),
        (
            " (true] }}",
            "unexpected token \"]\" while parsing closing ')' of nested expression (...). expecting \")\"",
        ),
        (
            " join('a' 'b') }}",
            "unexpected token \"STRING\" while parsing arguments of function call. expecting \",\", \")\"",
        ),
        (
            " true other inputs }}",
            "parser did not reach end of input after parsing the expression. 2 remaining token(s) in the input: \"IDENT\", \"IDENT\"",
        ),
    ];
    for (source, message) in cases {
        assert_eq!(check_expression(source)[0].message, message, "{source}");
    }
}

#[test]
fn malformed_numbers_and_missing_end_markers() {
    for source in [
        " 01 }}",
        " 0x01 }}",
        " 1. }}",
        " 2147483648 }}",
        " 1e999 }}",
        " 1}}",
        " toJSON(.5)}}",
    ] {
        assert_eq!(check_expression(source), [], "{source}");
    }
    for (source, message) in [
        (
            " -word }}",
            "unexpected symbol \"-word\" while lexing number",
        ),
        (" 1e+ }}", "unexpected symbol \"1e+\" while lexing number"),
        (
            " -0x1f }}",
            "unexpected symbol \"-0x1f\" while lexing number",
        ),
        (" 'abc }}", "end of string literal"),
        (" github.ref", "unexpected EOF while lexing expression"),
        (" true }x", "end marker }}"),
        (" \"string\" }}", "only single quotes are available"),
    ] {
        assert!(
            check_expression(source)[0].message.contains(message),
            "{source}"
        );
    }
}

#[test]
fn unicode_offsets_count_bytes_not_characters() {
    let source = " 'é🙂' == unknown }}";
    assert_eq!(
        check_expression(source)[0].offset,
        source.find("unknown").unwrap()
    );
    let source = " 'é🙂' && λ }}";
    let error = &check_expression(source)[0];
    assert_eq!(error.offset, source.find('λ').unwrap());
    assert!(error.message.contains("character 'λ'"));
}

#[test]
fn invisible_unicode_and_nul_match_reference_diagnostics() {
    for (character, escaped) in [('\u{200b}', "\\u200b"), ('\u{feff}', "\\ufeff")] {
        let source = format!(" true && {character} }}}}");
        let error = &check_expression(&source)[0];
        assert_eq!(error.offset, 9);
        assert!(error.message.contains(&format!("character '{escaped}'")));
    }
    for source in [" 'a\0b' }}", " true && \0 }}", " 1e\0 }}"] {
        let error = &check_expression(source)[0];
        assert_eq!(error.offset, source.find('\0').unwrap());
        assert_eq!(
            error.message,
            "scan error while lexing expression: invalid character NUL"
        );
    }
}

#[test]
fn nesting_beyond_the_parser_limit_is_an_error_without_overflowing_the_stack() {
    let deep = format!("{}true{} }}}}", "(".repeat(1000), ")".repeat(1000));
    assert!(
        check_expression(&deep)[0]
            .message
            .contains("nesting exceeds")
    );
    let unary = format!("{}true }}}}", "!".repeat(1000));
    assert!(
        check_expression(&unary)[0]
            .message
            .contains("nesting exceeds")
    );
    let postfix = format!("github{} }}}}", ".event".repeat(20_000));
    assert!(
        check_expression(&postfix)[0]
            .message
            .contains("nesting exceeds")
    );
}

#[test]
fn chains_deeper_than_the_runner_limit_are_reported() {
    let postfix = format!("github{} }}}}", ".event".repeat(60));
    assert_eq!(
        check_expression(&postfix)[0].message,
        "exceeded max expression depth 50"
    );
}
