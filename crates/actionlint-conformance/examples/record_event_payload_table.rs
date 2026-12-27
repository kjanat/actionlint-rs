use std::process::ExitCode;

use actionlint_conformance_testing::source_generators::event_payload_table::generate_event_payload_table;
use actionlint_conformance_testing::source_generators::event_payload_table::generated_event_payload_table_path;
use actionlint_conformance_testing::source_generators::event_payload_table::payload_catalogue_path;

fn main() -> ExitCode {
    let catalogue_path = payload_catalogue_path();
    let table_path = generated_event_payload_table_path();
    let recorded = std::fs::read_to_string(&catalogue_path)
        .map_err(|error| format!("{}: {error}", catalogue_path.display()))
        .and_then(|catalogue| {
            generate_event_payload_table(&catalogue).map_err(|error| error.to_string())
        })
        .and_then(|table| {
            std::fs::write(&table_path, &table)
                .map(|()| table.len())
                .map_err(|error| format!("{}: {error}", table_path.display()))
        });
    match recorded {
        Ok(length) => {
            println!("Recorded {length} bytes in {}", table_path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
