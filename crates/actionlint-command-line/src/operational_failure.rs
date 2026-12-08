use std::fmt::Display;

use fujo::CliError;

pub const OPERATIONAL_FAILURE_EXIT_STATUS: i32 = 2;

pub fn operational_failure(code: &str, error: impl Display) -> CliError {
    CliError::new(code, error.to_string()).exit_code(OPERATIONAL_FAILURE_EXIT_STATUS)
}
