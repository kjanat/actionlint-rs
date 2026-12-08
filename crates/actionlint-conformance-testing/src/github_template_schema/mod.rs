mod allowed_context;
mod definition;
mod errors;
mod loader;
mod names;
mod path;
mod query;

pub use allowed_context::{AllowedContext, MaximumArgumentCount};
pub use definition::{
    Definition, DefinitionShape, GithubTemplateSchema, LooseEntries, PropertyDefinition, ShapeKind,
};
pub use errors::{JsonValueKind, SchemaLoadError, SchemaLocation, SchemaQueryError};
pub use names::{ContextName, DefinitionName, FunctionName, PropertyName};
pub use path::{SchemaPath, SchemaPathError, SchemaPathSegment};
pub use query::{PropertyListing, ReachedDefinition};

pub const WORKFLOW_ROOT_DEFINITION_NAME: &str = "workflow-root";
pub const WORKFLOW_STRICT_ROOT_DEFINITION_NAME: &str = "workflow-root-strict";
pub const ACTION_MANIFEST_ROOT_DEFINITION_NAME: &str = "action-root";
