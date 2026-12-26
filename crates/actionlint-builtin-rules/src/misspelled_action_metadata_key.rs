use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionManifestFile;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::MappingPosition;
use actionlint_workflow_documents::model::ResemblanceToAnAbsentDocumentedKey;

pub struct MisspelledActionMetadataKey;

pub const KEY_ONE_EDIT_FROM_DOCUMENTED_KEY: RuleCode =
    RuleCode::new("key-one-edit-from-documented-key", Severity::Warning)
        .reporting_text_without_effect()
        .reported_on_the_calling_line_as(Severity::Error);

impl Rule for MisspelledActionMetadataKey {
    type Subject = ActionManifestFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "misspelled-action-metadata-key",
        "Report an extra action manifest or input key one edit away from a documented key it lacks",
        &[&KEY_ONE_EDIT_FROM_DOCUMENTED_KEY],
    );

    fn check<'project>(
        &self,
        subject: &&'project ActionManifest,
        _context: &RuleContext<'project, ActionManifestFile>,
        report: &mut Reporter,
    ) {
        let inputs = subject
            .inputs
            .iter()
            .flat_map(|section| &section.declarations);
        for key in &subject.unrecognized.unknown_keys {
            let ResemblanceToAnAbsentDocumentedKey::OneEditFromAnAbsentDocumentedKey {
                documented_key,
            } = key.resemblance_to_an_absent_documented_key
            else {
                continue;
            };
            let subject = if key.position == MappingPosition::ActionInput {
                let Some(input) = inputs
                    .clone()
                    .find(|input| input.span.contains_span(key.key.span))
                else {
                    continue;
                };
                format!(" of input \"{}\"", input.id.value)
            } else {
                String::new()
            };
            report.report_with_fix(
                &KEY_ONE_EDIT_FROM_DOCUMENTED_KEY,
                key.key.span,
                DiagnosticWording::stating(format!(
                    "key \"{}\"{subject} should be \"{documented_key}\"",
                    key.key.value
                )),
                ProposedFix {
                    title: format!("Rename \"{}\" to \"{documented_key}\"", key.key.value),
                    applicability: FixApplicability::NeedsReview,
                    edits: vec![ProposedEdit {
                        span: key.key.span,
                        replacement: documented_key.to_owned(),
                    }],
                },
            );
        }
    }
}
