use fujo::Flag;
use fujo::Required;
use fujo::flag;

use crate::terminal_output::ReportDetail;

fujo::flags! {
    pub struct ReportDetailFlags => ReportDetailValues {
        verbose: Flag<bool, Required>,
        debug: Flag<bool, Required>,
    }
}

pub fn report_detail_flags() -> ReportDetailFlags {
    ReportDetailFlags {
        verbose: flag::boolean("verbose").describe(
            "Show information findings too, and count the hidden findings in remote files",
        ),
        debug: flag::boolean("debug").describe(
            "Show what --verbose shows, and a note for each value or script that a rule could not check. In check, plugins named with --plugin can write to standard output when reports go to files or use pretty. When a plugin writes, pretty findings go to standard error",
        ),
    }
}

pub fn report_detail(values: &ReportDetailValues<'_>) -> ReportDetail {
    match (*values.verbose, *values.debug) {
        (_, true) => ReportDetail::InformationAndEveryNote,
        (true, false) => ReportDetail::InformationToo,
        (false, false) => ReportDetail::ErrorsAndWarnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbose_adds_information_and_debug_adds_every_note() {
        let detail = |verbose: bool, debug: bool| {
            report_detail(&ReportDetailValues {
                verbose: &verbose,
                debug: &debug,
            })
        };
        similar_asserts::assert_eq!(
            actual: [
                detail(false, false),
                detail(true, false),
                detail(false, true),
                detail(true, true),
            ],
            expected: [
                ReportDetail::ErrorsAndWarnings,
                ReportDetail::InformationToo,
                ReportDetail::InformationAndEveryNote,
                ReportDetail::InformationAndEveryNote,
            ],
        );
    }
}
