use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::ConfigurationChoice;
use actionlint_lsp_stdio::LanguageServerHost;
use actionlint_lsp_stdio::serve_stdio;
use actionlint_native_host_implementations::clock::SystemClock;
use actionlint_native_host_implementations::clock::today_in_utc;
use actionlint_native_host_implementations::native_http_client::NativeHttpClient;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use fujo::Command;
use fujo::Flag;
use fujo::Required;

use crate::check_error_help::enforced_policy_error_message;
use crate::native_check_host::HTTP_USER_AGENT;
use crate::native_check_host::NativeCheckHost;
use crate::operational_failure::operational_failure;
use crate::project_input_flags::configuration_choice_from_environment;
use crate::project_input_flags::enforce_policy_flag;
use crate::project_input_flags::with_downloaded_enforced_policies;
use crate::runner_input_flags::RunnerInputFlags;
use crate::runner_input_flags::read_runner_snapshot;
use crate::runner_input_flags::runner_host_inputs;
use crate::runner_input_flags::runner_input_flags;

fujo::inputs! {
    pub struct LanguageServerInputs => LanguageServerValues {
        enforce_policy: Flag<Vec<PathBuf>, Required>,
        runners: RunnerInputFlags,
    }
}

impl LanguageServerHost for NativeCheckHost {
    fn check_environment(&self) -> CheckEnvironment<'_> {
        self.environment()
    }

    fn check_error_help(error: &CheckError) -> Option<&'static str> {
        crate::check_error_help::check_error_help(error)
    }

    fn today(&self) -> CalendarDate {
        today_in_utc(&SystemClock)
    }
}

pub fn language_server_command() -> Command {
    Command::new("lsp")
        .describe("Start the language server on standard input and output")
        .inputs(LanguageServerInputs {
            enforce_policy: enforce_policy_flag(),
            runners: runner_input_flags(),
        })
        .action(|context, values: LanguageServerValues<'_>, ()| {
            let settings = with_downloaded_enforced_policies(
                CheckSettings {
                    configuration: configuration_choice_from_environment(
                        ConfigurationChoice::DiscoverInProjectRoot,
                    ),
                    runner_host_inputs: runner_host_inputs(&values.runners, &read_runner_snapshot)?,
                    enforced_lifecycle_policy_files: values.enforce_policy.clone(),
                    ..CheckSettings::default()
                },
                &NativeHttpClient::new(HTTP_USER_AGENT),
                context.out,
            )
            .map_err(|error| {
                operational_failure(
                    "LANGUAGE_SERVER_FAILED",
                    enforced_policy_error_message(&error),
                )
            })?;
            let status = serve_stdio(NativeCheckHost::new(), &settings)
                .map_err(|error| operational_failure("LANGUAGE_SERVER_FAILED", error))?;
            context.out.set_exit_code(status);
            Ok(())
        })
}
