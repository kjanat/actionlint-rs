use std::process::ExitCode;

use actionlint_conformance_testing::GithubTemplateSchema;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::generate_loose_mapping_definitions;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::generated_loose_mapping_definitions_path;

fn main() -> ExitCode {
    let table_path = generated_loose_mapping_definitions_path();
    let recorded = GithubTemplateSchema::workflow()
        .and_then(|workflow| Ok((workflow, GithubTemplateSchema::action_manifest()?)))
        .map_err(|error| format!("{error:?}"))
        .and_then(|(workflow, action_manifest)| {
            generate_loose_mapping_definitions(&workflow, &action_manifest)
                .map_err(|error| error.to_string())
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
