use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use actionlint_conformance_testing::reference_conformance::CaseIdentifier;
use actionlint_conformance_testing::reference_conformance::InputFingerprint;
use actionlint_conformance_testing::reference_conformance::ParserVerdict;
use actionlint_conformance_testing::reference_conformance::ReferenceCaseInputs;
use actionlint_conformance_testing::reference_conformance::YamlDotNetVerdict;
use actionlint_conformance_testing::reference_conformance::YamlDotNetVerdicts;
use actionlint_conformance_testing::reference_conformance::read_yamldotnet_verdicts;
use actionlint_conformance_testing::reference_conformance::reference_case_inputs;
use actionlint_conformance_testing::reference_conformance::rust_parser_verdict;
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;

const YAMLDOTNET_VERDICTS_FILE: &str = "yamldotnet_verdicts.json";

const UNDEFINED_ALIAS_REASON: &str = "YamlDotNet's Parser emits an alias event for an undefined anchor. The runner rejects the file in YamlObjectReader.cs:408 with \"Unknown anchor\", and the Rust parser reports UndefinedAlias as GitHub rejecting the file";

const REMAINING_DIFFERENCES: [(&str, &str); 2] = [
    (
        "languageservices/languageservice/src/validate.yaml-anchors.test.ts/should handle undefined alias references",
        UNDEFINED_ALIAS_REASON,
    ),
    ("yamldotnet-probe/undefined-alias", UNDEFINED_ALIAS_REASON),
];

struct VerdictRun {
    recorded: YamlDotNetVerdicts,
    inputs: ReferenceCaseInputs,
}

static VERDICT_RUN: LazyLock<Result<VerdictRun, String>> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(YAMLDOTNET_VERDICTS_FILE);
    Ok(VerdictRun {
        recorded: read_yamldotnet_verdicts(&path)
            .map_err(|error| format!("{YAMLDOTNET_VERDICTS_FILE}: {error:?}"))?,
        inputs: reference_case_inputs()
            .map_err(|error| format!("{error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}"))?,
    })
});

fn verdict_run() -> &'static VerdictRun {
    VERDICT_RUN
        .as_ref()
        .unwrap_or_else(|reason| panic!("{reason}"))
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_recorded_verdicts_come_from_yamldotnet_5_3_0_on_the_current_inputs() {
    let run = verdict_run();
    similar_asserts::assert_eq!(
        actual: run.recorded.parser,
        expected: "YamlDotNet.Signed 5.3.0 YamlDotNet.Core.Parser"
    );
    let recorded: BTreeMap<&CaseIdentifier, &InputFingerprint> = run
        .recorded
        .cases
        .iter()
        .map(|(identifier, case)| (identifier, &case.input_fingerprint))
        .collect();
    let current: BTreeMap<&CaseIdentifier, &InputFingerprint> = run
        .inputs
        .cases
        .iter()
        .map(|case| (&case.identifier, &case.input_fingerprint))
        .collect();
    similar_asserts::assert_eq!(
        actual: recorded, expected: current,
        "regenerate {YAMLDOTNET_VERDICTS_FILE} with tools/yamldotnet-verdicts"
    );
}

#[test]
fn the_rust_parser_accepts_and_rejects_what_yamldotnet_does() {
    let run = verdict_run();
    let mut differences: BTreeMap<&CaseIdentifier, (&YamlDotNetVerdict, ParserVerdict)> =
        BTreeMap::new();
    for case in &run.inputs.cases {
        let Some(recorded) = run
            .recorded
            .cases
            .get(&case.identifier)
            .filter(|recorded| recorded.input_fingerprint == case.input_fingerprint)
        else {
            continue;
        };
        let rust = rust_parser_verdict(&case.input).unwrap();
        if ParserVerdict::from(&recorded.verdict) != rust {
            differences.insert(&case.identifier, (&recorded.verdict, rust));
        }
    }
    let listed: BTreeMap<&str, &str> = REMAINING_DIFFERENCES.into_iter().collect();
    let observed: Vec<&str> = differences.keys().map(|case| case.as_str()).collect();
    let unlisted: Vec<String> = differences
        .iter()
        .filter(|(case, _)| !listed.contains_key(case.as_str()))
        .map(|(case, (yamldotnet, rust))| {
            format!("{case}: YamlDotNet {yamldotnet:?}, Rust {rust:?}")
        })
        .collect();
    let resolved: Vec<&str> = listed
        .keys()
        .filter(|case| !observed.contains(case))
        .copied()
        .collect();
    similar_asserts::assert_eq!(
        actual: (unlisted, resolved),
        expected: (Vec::<String>::new(), Vec::<&str>::new()),
    );
}
