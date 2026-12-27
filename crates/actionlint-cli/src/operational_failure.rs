use std::fmt::Display;

use fujo::CliError;

pub const OPERATIONAL_FAILURE_EXIT_STATUS: i32 = 2;

pub fn operational_failure(code: &str, error: impl Display) -> CliError {
    CliError::new(code, error.to_string()).exit_code(OPERATIONAL_FAILURE_EXIT_STATUS)
}

/// fujo prints the help as its own line, `Hint: <help>`, under the statement.
///
/// - [`fujo-output` 0.3.0, `src/lib.rs`, lines 174 to 183][render-error]
///
/// [render-error]: https://docs.rs/crate/fujo-output/0.3.0/source/src/lib.rs#174-183
pub fn with_help(failure: CliError, help: Option<&str>) -> CliError {
    match help {
        Some(help) => failure.suggest(help),
        None => failure,
    }
}
