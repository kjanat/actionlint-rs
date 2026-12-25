use std::io::{self, Write};

use actionlint::report_rendering::{ProjectAnalysis, ReportFormat, write_report};
use actionlint_diagnostic::Diagnostic;
use indoc::indoc;

use crate::{ProjectWithOneSourceFile, complete_report_of, report_options, sample_error};

#[derive(Default)]
struct LengthsOfWrittenPieces(Vec<usize>);

impl Write for LengthsOfWrittenPieces {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.0.push(piece.len());
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_json_json_lines_sarif_or_github_report_is_written_in_pieces_no_larger_than_one_finding() {
    let project = ProjectWithOneSourceFile::named(
        "ci.yml",
        indoc! {r#"
            line-1
            line-2
            line-3
            line-4
            line-5
            line-6
            line-7
            line-8
        "#},
    );
    let findings: Vec<Diagnostic> = (1..=8)
        .map(|line| {
            sample_error(
                project.location_of("", &format!("line-{line}")),
                format!("finding {line}"),
            )
        })
        .collect();
    let lengths_of_pieces = |format, findings: &[Diagnostic]| {
        let mut pieces = LengthsOfWrittenPieces::default();
        let analysis = complete_report_of(findings.to_vec());
        let checked = ProjectAnalysis {
            project: &project.project,
            analysis: &analysis,
        };
        write_report(format, &[checked], report_options(), &mut pieces).unwrap();
        pieces.0
    };
    for format in [
        ReportFormat::Json,
        ReportFormat::JsonLines,
        ReportFormat::Sarif,
        ReportFormat::GitHubAnnotations,
    ] {
        let report_of_one_finding: usize = lengths_of_pieces(format, &findings[..1]).iter().sum();
        let larger_pieces: Vec<usize> = lengths_of_pieces(format, &findings)
            .into_iter()
            .filter(|length| *length > report_of_one_finding)
            .collect();
        similar_asserts::assert_eq!(actual: larger_pieces, expected: Vec::<usize>::new(), "{format}");
    }
}
