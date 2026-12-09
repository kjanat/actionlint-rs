use actionlint_diagnostic::{
    Diagnostic, DiagnosticCode, Fix, FixApplicability, Location, RuleId, Severity, TextEdit,
};
use actionlint_fix_application::{
    FixSelection, SkippedFixReason, SourceEditability, TextEditFailure, apply_text_edits,
    plan_fixes, unified_diff,
};
use actionlint_source_text::{ByteOffset, SourceId, Span};
use indoc::indoc;

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

fn edit(source: u32, start: u32, end: u32, replacement: &str) -> TextEdit {
    TextEdit {
        location: Location {
            source: SourceId::new(source),
            span: span(start, end),
        },
        replacement: replacement.to_owned(),
    }
}

fn fixed(title: &str, applicability: FixApplicability, edits: Vec<TextEdit>) -> Diagnostic {
    let location = edits[0].location;
    Diagnostic::new(
        RuleId::new("sample-rule").unwrap(),
        DiagnosticCode::new("sample-code").unwrap(),
        Severity::Warning,
        location,
        title,
    )
    .with_fix(Fix::new(title, applicability, edits).unwrap())
}

fn editable_except_source_nine(source: SourceId) -> SourceEditability {
    if source == SourceId::new(9) {
        SourceEditability::NotEditable
    } else {
        SourceEditability::Editable
    }
}

#[test]
fn plans_choose_fixes_by_applicability_editability_and_overlap() {
    let diagnostics = [
        fixed("first", FixApplicability::Safe, vec![edit(0, 0, 3, "abc")]),
        fixed(
            "overlapping",
            FixApplicability::Safe,
            vec![edit(0, 2, 4, "x")],
        ),
        fixed(
            "review",
            FixApplicability::NeedsReview,
            vec![edit(0, 6, 7, "y")],
        ),
        fixed("remote", FixApplicability::Safe, vec![edit(9, 0, 1, "z")]),
        fixed(
            "two sources",
            FixApplicability::Safe,
            vec![edit(1, 4, 4, "!"), edit(0, 8, 9, "w")],
        ),
        fixed(
            "same insertion",
            FixApplicability::Safe,
            vec![edit(1, 4, 4, "?")],
        ),
        Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Warning,
            edit(0, 0, 1, "").location,
            "no fix",
        ),
    ];
    let plan = plan_fixes(
        &diagnostics,
        FixSelection::SafeFixes,
        editable_except_source_nine,
    );
    let chosen: Vec<&str> = plan.chosen.iter().map(|fix| fix.fix.title()).collect();
    assert_eq!(chosen, ["first", "two sources"]);
    let skipped: Vec<(&str, SkippedFixReason)> = plan
        .skipped
        .iter()
        .map(|skipped| (skipped.fix.title(), skipped.reason))
        .collect();
    assert_eq!(
        skipped,
        [
            ("overlapping", SkippedFixReason::OverlapsAnEarlierFix),
            ("review", SkippedFixReason::NeedsReview),
            ("remote", SkippedFixReason::EditsASourceThatIsNotEditable),
            ("same insertion", SkippedFixReason::OverlapsAnEarlierFix),
        ]
    );
    let sources: Vec<(SourceId, Vec<TextEdit>)> = plan
        .edited_sources()
        .map(|(source, edits)| (source, edits.to_vec()))
        .collect();
    assert_eq!(
        sources,
        [
            (
                SourceId::new(0),
                vec![edit(0, 0, 3, "abc"), edit(0, 8, 9, "w")]
            ),
            (SourceId::new(1), vec![edit(1, 4, 4, "!")]),
        ]
    );
    assert!(!plan.is_empty());
    let with_review = plan_fixes(
        &diagnostics,
        FixSelection::SafeFixesAndFixesThatNeedReview,
        editable_except_source_nine,
    );
    assert!(
        with_review
            .chosen
            .iter()
            .any(|fix| fix.fix.title() == "review")
    );
    assert!(
        plan_fixes(
            &diagnostics[6..],
            FixSelection::SafeFixes,
            editable_except_source_nine
        )
        .is_empty()
    );
}

#[test]
fn edits_apply_in_offset_order_and_report_broken_spans() {
    let text = "steps: [a, b]\n";
    assert_eq!(
        apply_text_edits(
            text,
            &[
                edit(0, 11, 12, "beta"),
                edit(0, 8, 9, "alpha"),
                edit(0, 12, 12, ",")
            ]
        ),
        Ok("steps: [alpha, beta,]\n".to_owned())
    );
    assert_eq!(apply_text_edits(text, &[]), Ok(text.to_owned()));
    assert_eq!(
        apply_text_edits(text, &[edit(0, 10, 20, "")]),
        Err(TextEditFailure::SpanOutsideText { span: span(10, 20) })
    );
    assert_eq!(
        apply_text_edits("é", &[edit(0, 1, 2, "")]),
        Err(TextEditFailure::SpanSplitsCharacter { span: span(1, 2) })
    );
    assert_eq!(
        apply_text_edits(text, &[edit(0, 1, 4, ""), edit(0, 3, 5, "")]),
        Err(TextEditFailure::OverlappingEdits {
            first: span(1, 4),
            second: span(3, 5)
        })
    );
    assert_eq!(
        apply_text_edits(text, &[edit(0, 2, 2, "a"), edit(0, 2, 2, "b")]),
        Err(TextEditFailure::OverlappingEdits {
            first: span(2, 2),
            second: span(2, 2)
        })
    );
    assert_eq!(
        TextEditFailure::SpanOutsideText { span: span(10, 20) }.to_string(),
        "edit at bytes 10..20 lies outside the text"
    );
    assert_eq!(
        TextEditFailure::SpanSplitsCharacter { span: span(1, 2) }.to_string(),
        "edit at bytes 1..2 splits a character"
    );
    assert_eq!(
        TextEditFailure::OverlappingEdits {
            first: span(1, 4),
            second: span(3, 5)
        }
        .to_string(),
        "edits at bytes 1..4 and 3..5 overlap"
    );
}

#[test]
fn unified_diffs_show_changed_lines_with_three_lines_of_context() {
    let before: String = (1..=12).map(|line| format!("line {line}\n")).collect();
    let after = before
        .replace("line 2\n", "line two\n")
        .replace("line 11\n", "")
        .replace(
            "line 12\n",
            indoc! {r#"
            line 12
            line 13
        "#},
        );
    assert_eq!(
        unified_diff("ci.yml", &before, &after),
        concat!(
            "--- a/ci.yml\n",
            "+++ b/ci.yml\n",
            "@@ -1,5 +1,5 @@\n",
            " line 1\n",
            "-line 2\n",
            "+line two\n",
            " line 3\n",
            " line 4\n",
            " line 5\n",
            "@@ -8,5 +8,5 @@\n",
            " line 8\n",
            " line 9\n",
            " line 10\n",
            "-line 11\n",
            " line 12\n",
            "+line 13\n",
        )
    );
    assert_eq!(unified_diff("ci.yml", &before, &before), "");
    assert_eq!(
        unified_diff("a.yml", "old", "new\n"),
        indoc! {r#"
            --- a/a.yml
            +++ b/a.yml
            @@ -1 +1 @@
            -old
            \ No newline at end of file
            +new
        "#}
    );
    assert_eq!(
        unified_diff("a.yml", "", "new\n"),
        indoc! {r#"
            --- a/a.yml
            +++ b/a.yml
            @@ -0,0 +1 @@
            +new
        "#}
    );
}

#[test]
fn applying_a_plan_twice_changes_nothing_the_second_time() {
    let text = "name: x\n";
    let diagnostics = [fixed(
        "rename",
        FixApplicability::Safe,
        vec![edit(0, 6, 7, "y")],
    )];
    let plan = plan_fixes(&diagnostics, FixSelection::SafeFixes, |_| {
        SourceEditability::Editable
    });
    let (_, edits) = plan.edited_sources().next().unwrap();
    let once = apply_text_edits(text, edits).unwrap();
    assert_eq!(once, "name: y\n");
    assert_eq!(apply_text_edits(&once, edits).unwrap(), once);
}
