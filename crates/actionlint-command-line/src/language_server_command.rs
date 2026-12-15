use actionlint::{CalendarDate, CheckEnvironment, CommandLineSettings, ConfigurationChoice};
use actionlint_language_server::{LanguageServerHost, ServerExit, serve};
use fujo::Command;
use lsp_server::Connection;

use crate::operational_failure::operational_failure;
use crate::project_input_flags::{NativeCheckHost, configuration_choice_from_environment};
use crate::runner_input_flags::{
    RunnerInputValues, read_runner_snapshot, runner_host_inputs, runner_input_flags, today_in_utc,
};

/// LSP 3.17 "exit": the server exits with code 0 after a shutdown request and with code 1
/// otherwise.
fn exit_status_of(exit: ServerExit) -> i32 {
    match exit {
        ServerExit::ExitAfterShutdownRequest => 0,
        ServerExit::ExitWithoutShutdownRequest => 1,
    }
}

impl LanguageServerHost for NativeCheckHost {
    fn check_environment(&self) -> CheckEnvironment<'_> {
        self.environment()
    }

    fn today(&self) -> CalendarDate {
        today_in_utc()
    }
}

pub fn language_server_command() -> Command {
    Command::new("lsp")
        .describe("Start the language server on standard input and output")
        .inputs(runner_input_flags())
        .action(|context, runners: RunnerInputValues<'_>, ()| {
            let settings = CommandLineSettings {
                configuration: configuration_choice_from_environment(
                    ConfigurationChoice::DiscoverInProjectRoot,
                ),
                runner_host_inputs: runner_host_inputs(&runners, &read_runner_snapshot)?,
                ..CommandLineSettings::default()
            };
            let (connection, input_output_threads) = Connection::stdio();
            let exit = serve(&connection, NativeCheckHost::new(), &settings)
                .map_err(|error| operational_failure("LANGUAGE_SERVER_FAILED", error))?;
            drop(connection);
            input_output_threads
                .join()
                .map_err(|error| operational_failure("LANGUAGE_SERVER_FAILED", error))?;
            context.out.set_exit_code(exit_status_of(exit));
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_status_tells_whether_shutdown_came_first() {
        similar_asserts::assert_eq!(actual: exit_status_of(ServerExit::ExitAfterShutdownRequest), expected: 0);
        similar_asserts::assert_eq!(actual: exit_status_of(ServerExit::ExitWithoutShutdownRequest), expected: 1);
    }
}
