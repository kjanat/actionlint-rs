use crate::lowering::loose_mapping_definitions::LOOSE_MAPPING_VALUES;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::model::DocumentKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum InsertedCollectionAcceptance {
    Accepted,
    NotExpected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LooseMappingValue {
    pub mapping: InsertedCollectionAcceptance,
    pub sequence: InsertedCollectionAcceptance,
}

/// The runner reads the value of an expression key, `${{ insert }}` included, in a mapping
/// without properties as the loose value type of that mapping. A mapping or sequence there fails
/// when that type takes none.
///
/// - Expression key of a mapping without properties: [`TemplateReader.cs`, lines 315 to
///   323][all-loose]
/// - Expression key of a mapping with properties, read as `any`: [`TemplateReader.cs`, line
///   196][well-known]
///
/// [all-loose]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L315-L323
/// [well-known]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L196
pub(crate) fn loose_mapping_value(
    document: DocumentKind,
    definition: LooseMappingDefinition,
) -> Option<LooseMappingValue> {
    LOOSE_MAPPING_VALUES
        .iter()
        .find(|(kind, known, _)| *kind == document && *known == definition)
        .map(|(_, _, value)| *value)
}
