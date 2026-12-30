use actionlint::report_rendering::REPORT_FORMATS;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::UnknownReportFormat;

#[test]
fn every_format_name_parses_back_to_its_format() {
    similar_asserts::assert_eq!(
        actual: REPORT_FORMATS.map(|format| (format.name(), format.to_string(), format.name().parse())),
        expected: [
            ("pretty", ReportFormat::Pretty),
            ("text", ReportFormat::Text),
            ("oneline", ReportFormat::OneLine),
            ("gcc", ReportFormat::Gcc),
            ("json", ReportFormat::Json),
            ("jsonl", ReportFormat::JsonLines),
            ("sarif", ReportFormat::Sarif),
            ("github", ReportFormat::GitHubAnnotations),
        ]
        .map(|(name, format)| (name, name.to_owned(), Ok(format))),
    );
}

#[test]
fn unknown_format_name_error_lists_formats() {
    let error = "xml".parse::<ReportFormat>().unwrap_err();
    similar_asserts::assert_eq!(
        actual: (&error, error.to_string(), error.help()),
        expected: (
            &UnknownReportFormat("xml".to_owned()),
            "unknown report format \"xml\"".to_owned(),
            "choose pretty, text, oneline, gcc, json, jsonl, sarif, github".to_owned(),
        ),
    );
}

#[test]
fn json_json_lines_and_sarif_are_structured_formats() {
    similar_asserts::assert_eq!(
        actual: REPORT_FORMATS
            .into_iter()
            .filter(|format| format.is_structured())
            .collect::<Vec<_>>(),
        expected: [
            ReportFormat::Json,
            ReportFormat::JsonLines,
            ReportFormat::Sarif,
        ],
    );
}
