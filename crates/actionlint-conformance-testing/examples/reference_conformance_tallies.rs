use std::path::Path;
use std::process::ExitCode;

use actionlint_conformance_testing::reference_conformance::AssessmentCategory;
use actionlint_conformance_testing::reference_conformance::ReferenceProject;
use actionlint_conformance_testing::reference_conformance::compare_with_records;
use actionlint_conformance_testing::reference_conformance::observe_reference;
use actionlint_conformance_testing::reference_conformance::read_recorded_differences;
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;

fn main() -> ExitCode {
    let mut observations = Vec::new();
    for reference in ReferenceProject::ALL {
        match observe_reference(reference) {
            Ok(observed) => observations.extend(observed),
            Err(error) => {
                eprintln!("{reference:?}: {error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}");
                return ExitCode::FAILURE;
            }
        }
    }
    let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("reference_differences.json");
    let recorded = match read_recorded_differences(&recorded_path) {
        Ok(recorded) => recorded,
        Err(error) => {
            eprintln!("{}: {error:?}", recorded_path.display());
            return ExitCode::FAILURE;
        }
    };
    let report = compare_with_records(&observations, &recorded);
    println!(
        "{} observations, {} assessment groups",
        observations.len(),
        recorded.assessment_groups.len()
    );
    println!("reference                cases  agreements  differences");
    for (reference, tally) in &report.tallies {
        println!(
            "{:<24} {:>5}  {:>10}  {:>11}",
            reference.case_identifier_prefix(),
            tally.cases,
            tally.agreements,
            tally.differences
        );
    }
    println!("current assessed cases per category");
    for reference in ReferenceProject::ALL {
        for category in AssessmentCategory::ALL {
            let count = report
                .current_cases_by_category
                .get(&(reference, category))
                .copied()
                .unwrap_or(0);
            if count > 0 {
                println!(
                    "{:<24} {:<20} {count:>5}",
                    reference.case_identifier_prefix(),
                    category.name()
                );
            }
        }
    }
    ExitCode::SUCCESS
}
