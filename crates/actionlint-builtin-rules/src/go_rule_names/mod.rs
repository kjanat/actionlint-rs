mod go_code_correspondences;

use actionlint_rule_analysis::legacy_rule_names::CorrespondingCheck;
use actionlint_rule_analysis::legacy_rule_names::GoRuleCorrespondence;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;

pub use self::go_code_correspondences::GO_CODE_CORRESPONDENCES;

/// The rule ids and the codes of the Go implementation that select rules of
/// [`builtin_rule_set`](crate::builtin_rule_set), of the suppression policy or of the plugin
/// `plugins/rshellcheck`.
pub const GO_RULE_NAMES: LegacyRuleNames = LegacyRuleNames {
    go_rules: GO_RULE_CORRESPONDENCES,
    go_codes: GO_CODE_CORRESPONDENCES,
};

/// Each entry lists the checks of this implementation that report what the Go rule reported, from
/// the findings that both implementations report at one position of an input of
/// `crates/actionlint-conformance-testing/go_findings.json` and the `container-runner` entry of
/// the Go rule documentation.
///
/// The build script reads the entries from `go_rule_correspondences.json`, and
/// `scripts/compare.mjs` pairs Go and Rust findings with the same file.
///
/// - `container-runner`: [`docs/rules.md`, lines 152 to 159][container-runner]
/// - `glob` checks the pattern of `snapshot.version`: [`glob.go`, lines 82 to 99][glob-snapshot]
///
/// [container-runner]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L152-L159
/// [glob-snapshot]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/glob.go#L82-L99
pub const GO_RULE_CORRESPONDENCES: &[GoRuleCorrespondence] =
    include!(concat!(env!("OUT_DIR"), "/go_rule_correspondences.rs"));
