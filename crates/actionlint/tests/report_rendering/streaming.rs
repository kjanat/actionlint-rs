use std::io::Write;
use std::io::{self};

use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::REPORT_FORMATS;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::write_report;
use actionlint_diagnostics::Diagnostic;
use indoc::indoc;

use crate::ProjectWithOneSourceFile;
use crate::complete_report_of;
use crate::report_options;
use crate::sample_error;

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

struct WriterThatRefusesOnePiece {
    index_of_the_refused_piece: usize,
    offered_pieces: usize,
}

impl Write for WriterThatRefusesOnePiece {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        let index = self.offered_pieces;
        self.offered_pieces += 1;
        if index == self.index_of_the_refused_piece {
            Err(io::ErrorKind::StorageFull.into())
        } else {
            Ok(piece.len())
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn one_finding_on_each_line(project: &ProjectWithOneSourceFile, lines: usize) -> Vec<Diagnostic> {
    (1..=lines)
        .map(|line| {
            sample_error(
                project.location_of("", &format!("line-{line}")),
                format!("finding {line}"),
            )
        })
        .collect()
}

#[test]
fn a_pretty_json_json_lines_sarif_or_github_report_is_written_in_pieces_no_larger_than_one_finding()
{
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
    let findings = one_finding_on_each_line(&project, 8);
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
        ReportFormat::Pretty,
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

#[test]
fn every_report_format_returns_the_error_of_each_piece_that_the_writer_refuses() {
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
            line-9
            line-10
            line-11
        "#},
    );
    let analysis = complete_report_of(one_finding_on_each_line(&project, 11));
    let checked = [ProjectAnalysis {
        project: &project.project,
        analysis: &analysis,
    }];
    for format in REPORT_FORMATS {
        let mut pieces = LengthsOfWrittenPieces::default();
        write_report(format, &checked, report_options(), &mut pieces).unwrap();
        let errors: Vec<Option<io::ErrorKind>> = (0..pieces.0.len())
            .map(|index_of_the_refused_piece| {
                let mut writer = WriterThatRefusesOnePiece {
                    index_of_the_refused_piece,
                    offered_pieces: 0,
                };
                write_report(format, &checked, report_options(), &mut writer)
                    .err()
                    .map(|error| error.kind())
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: errors,
            expected: vec![Some(io::ErrorKind::StorageFull); pieces.0.len()],
            "{format}",
        );
    }
}
