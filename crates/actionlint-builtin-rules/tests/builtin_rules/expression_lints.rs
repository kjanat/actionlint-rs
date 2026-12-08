use crate::common::{ProjectFixture, findings, texts};

fn expression_findings(expression: &str, rule: &str) -> Vec<(String, String)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [ubuntu-latest]\n        task: [a]\n    steps:\n      - run: echo ${{{{ {expression} }}}}\n"
        ),
    );
    findings(&fixture.build(), rule)
        .into_iter()
        .map(|finding| (finding.text, finding.message))
        .collect()
}

#[test]
fn swapped_starts_with_ends_with_arguments_follows_the_go_cases() {
    let rule = "swapped-startswith-endswith-arguments";
    assert_eq!(
        expression_findings(
            "case(startsWith('windows-', matrix.os) && startsWith(matrix.task, 'test:tinygo:wasip'), 10, 5)",
            rule
        ),
        [(
            "startsWith('windows-', matrix.os)".to_owned(),
            "startsWith() tests whether the string literal \"windows-\" starts with the second argument; to test the second argument for the prefix \"windows-\", swap the arguments".to_owned()
        )]
    );
    assert_eq!(
        expression_findings("endsWith('-latest', matrix.os)", rule)[0].1,
        "endsWith() tests whether the string literal \"-latest\" ends with the second argument; to test the second argument for the suffix \"-latest\", swap the arguments"
    );
    assert_eq!(
        expression_findings("STARTSWITH('refs/tags/', format('{0}', github.ref))", rule)[0].1,
        "STARTSWITH() tests whether the string literal \"refs/tags/\" starts with the second argument; to test the second argument for the prefix \"refs/tags/\", swap the arguments"
    );
    for quiet in [
        "case(startsWith(matrix.os, 'windows-') && startsWith(matrix.task, 'test:tinygo:wasip'), 10, 5)",
        "endsWith(matrix.os, '-latest')",
        "startsWith('hello, world', 'hello')",
        "startsWith('42foo', 42)",
        "endsWith('true', true)",
        "startsWith('x', null)",
        "contains('push pull_request', github.event_name)",
        "false && startsWith('windows-', matrix.os)",
    ] {
        assert_eq!(expression_findings(quiet, rule), [], "{quiet}");
    }
}

#[test]
fn join_literal_follows_the_go_cases() {
    let rule = "join-literal";
    for (expression, count) in [
        ("join('[github.server_url,github.repository]', '/')", 1),
        ("join('ordinary text', '/')", 1),
        ("join('')", 1),
        ("JOIN('x', fromJSON('broken'))", 1),
        ("false && join('unused', '/')", 0),
        ("join(env.VALUE, '/')", 0),
        ("join(fromJSON('[\"a\", \"b\"]'), '/')", 0),
        ("join(true, '/')", 0),
        ("join('a', '/', 'extra')", 0),
    ] {
        assert_eq!(
            expression_findings(expression, rule).len(),
            count,
            "{expression}"
        );
    }
}

#[test]
fn unsound_ternary_reports_an_always_falsy_middle_operand() {
    let rule = "unsound-ternary";
    for (expression, middle) in [
        (
            "github.ref == 'refs/heads/main' && '' || 'fallback'",
            Some("''"),
        ),
        ("matrix.os && false || true", Some("false")),
        ("matrix.os && 0 || 1", Some("0")),
        ("matrix.os && null || 'x'", Some("null")),
        ("matrix.os && !'text' || 'x'", Some("!'text'")),
        (
            "matrix.os && ('' && matrix.task) || 'x'",
            Some("('' && matrix.task)"),
        ),
        ("matrix.os && 'yes' || 'no'", None),
        ("matrix.os && matrix.task || 'no'", None),
        ("matrix.os || '' || 'no'", None),
    ] {
        let found: Vec<String> = expression_findings(expression, rule)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(
            found,
            middle.into_iter().collect::<Vec<_>>(),
            "{expression}"
        );
    }
    assert_eq!(
        expression_findings("matrix.os && '' || 'x'", rule)[0].1,
        "the middle operand of a && b || c is always falsy, so the expression always yields the fallback c; use case(), or give b a truthy value"
    );
}

#[test]
fn expression_lints_report_every_expression_owner() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\nrun-name: ${{ github.ref && '' || 'x' }}\njobs:\n  test:\n    if: startsWith('refs/', github.ref)\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ join('a') }}\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\ninputs:\n  x:\n    description: x\n    default: ${{ endsWith('-x', github.ref) }}\nruns:\n  using: composite\n  steps:\n    - run: echo ${{ github.ref && false || true }}\n      shell: bash\n",
    );
    let project = fixture.build();
    let collect = |rule: &str| -> Vec<(String, String)> {
        texts(&findings(&project, rule))
            .into_iter()
            .map(|(document, _, text)| (document.to_owned(), text.to_owned()))
            .collect()
    };
    let pair = |document: &str, text: &str| (document.to_owned(), text.to_owned());
    assert_eq!(
        collect("unsound-ternary"),
        [pair("workflow.yml", "''"), pair("action.yml", "false")]
    );
    assert_eq!(
        collect("swapped-startswith-endswith-arguments"),
        [
            pair("workflow.yml", "startsWith('refs/', github.ref)"),
            pair("action.yml", "endsWith('-x', github.ref)"),
        ]
    );
    assert_eq!(collect("join-literal"), [pair("workflow.yml", "'a'")]);
}
