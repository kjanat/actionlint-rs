mod github_template_schema;
pub mod go_comparison;
pub mod go_diagnostic_inventory;
pub mod reference_conformance;
pub mod source_generators;
pub mod upstream_checkouts;

pub use github_template_schema::{
    ACTION_MANIFEST_ROOT_DEFINITION_NAME, AllowedContext, ContextName, Definition, DefinitionName,
    DefinitionShape, FunctionName, GithubTemplateSchema, JsonValueKind, LooseEntries,
    MaximumArgumentCount, PropertyDefinition, PropertyListing, PropertyName, ReachedDefinition,
    SchemaLoadError, SchemaLocation, SchemaPath, SchemaPathError, SchemaPathSegment,
    SchemaQueryError, ShapeKind, WORKFLOW_ROOT_DEFINITION_NAME,
    WORKFLOW_STRICT_ROOT_DEFINITION_NAME,
};
