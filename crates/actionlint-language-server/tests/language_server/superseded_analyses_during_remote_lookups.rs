use serde_json::json;

use crate::fix_validity_during_rechecks::{
    HeldRemoteLookups, repository, versioned_workspace_parameters,
};
use crate::{
    ServerExit, WORKFLOW_URI, WORKFLOW_WITH_SWAPPED_ARGUMENTS, range, run_server_with_remote_files,
    swapped_arguments_diagnostic,
};

const REMOTE_STEP: &str = "      - uses: actions/checkout@v4\n";

fn swapped_arguments_diagnostic_without_the_remote_step() -> serde_json::Value {
    let mut diagnostic = swapped_arguments_diagnostic();
    diagnostic["range"] = range((6, 12), (6, 48));
    diagnostic
}

#[test]
fn an_edit_that_drops_the_held_remote_step_publishes_before_the_lookup_returns() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let without_the_remote_step = WORKFLOW_WITH_SWAPPED_ARGUMENTS.replace(REMOTE_STEP, "");
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.initialize(versioned_workspace_parameters());
        client.open(WORKFLOW_URI, 1, &without_the_remote_step);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([swapped_arguments_diagnostic_without_the_remote_step()]),
        );
        lookups.wait_until_every_session_ends();
        for cycle in 0..3 {
            let version = 2 + cycle * 2;
            lookups.hold();
            client.replace_text(WORKFLOW_URI, version, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            lookups.wait_until_a_lookup_is_held();
            client.replace_text(WORKFLOW_URI, version + 1, &without_the_remote_step);
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(version + 1),
                json!([swapped_arguments_diagnostic_without_the_remote_step()]),
            );
            assert_eq!(lookups.live_sessions(), 1);
            lookups.release();
            lookups.wait_until_every_session_ends();
        }
        assert!(lookups.most_live_sessions() <= 2);
        client.replace_text(
            WORKFLOW_URI,
            8,
            &format!("{without_the_remote_step}# edited\n"),
        );
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(8),
            json!([swapped_arguments_diagnostic_without_the_remote_step()]),
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}
