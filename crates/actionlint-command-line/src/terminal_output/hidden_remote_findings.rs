use indoc::formatdoc;

use crate::terminal_output::ReportDetail;

/// The count of the findings that `--remote-findings failing` leaves out, and the flag that shows
/// them. The report without `--verbose` or `--debug` states neither.
pub(crate) fn hidden_remote_findings_lines(
    hidden_remote_findings: usize,
    detail: ReportDetail,
) -> String {
    let findings = match (detail, hidden_remote_findings) {
        (ReportDetail::ErrorsAndWarnings, _) | (_, 0) => return String::new(),
        (_, 1) => "1 finding".to_owned(),
        (_, several) => format!("{several} findings"),
    };
    formatdoc! {r#"
        {findings} in remote files hidden
            help: show them with --remote-findings all
    "#}
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    #[test]
    fn verbose_and_debug_count_the_hidden_remote_findings_and_name_the_flag_that_shows_them() {
        let one = indoc! {r#"
            1 finding in remote files hidden
                help: show them with --remote-findings all
        "#};
        let several = indoc! {r#"
            36 findings in remote files hidden
                help: show them with --remote-findings all
        "#};
        similar_asserts::assert_eq!(
            actual: [
                ReportDetail::ErrorsAndWarnings,
                ReportDetail::InformationToo,
                ReportDetail::InformationAndEveryNote,
            ]
            .map(|detail| [0, 1, 36].map(|hidden| hidden_remote_findings_lines(hidden, detail))),
            expected: [["", "", ""], ["", one, several], ["", one, several]]
                .map(|lines| lines.map(str::to_owned)),
        );
    }
}
