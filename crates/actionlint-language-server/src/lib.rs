mod analysis_notes;
mod callee_hover;
mod environment_variable_rename;
#[cfg(test)]
mod environment_variable_rename_tests;
mod file_uri;
mod finding_hover;
mod finding_syntax_context;
mod hover_content;
mod json_rpc_message;
#[cfg(not(target_arch = "wasm32"))]
mod language_server;
mod language_server_session;
mod navigation_links;
mod open_document_overlay;
mod position_conversion;
mod published_diagnostics;
mod published_finding_validity;
mod remote_document_files;
#[cfg(not(target_arch = "wasm32"))]
mod remote_document_files_in_directory;
mod rule_code_catalogue;
mod rule_explanation;
#[cfg(test)]
mod rule_explanation_tests;
mod snapshot_analysis;
mod text_change_mapping;
mod uses_rewrites;

pub use crate::analysis_notes::{AnalysisNote, analysis_notes};
pub use crate::file_uri::{FileUriProblem, file_uri_of_path, path_of_file_uri};
pub use crate::json_rpc_message::{
    JsonRpcErrorCode, JsonRpcMessage, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse,
    RequestId, ResponseError, ResponseOutcome,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::language_server::{LanguageServerError, LanguageServerHost, serve};
pub use crate::language_server_session::{
    ANALYSIS_INCOMPLETE_CODE, ANALYSIS_NOTES_METHOD, ClientMessageOutcome, FIX_ALL_KIND,
    FIX_ALL_TITLE, LanguageServerSession, LanguageServerSessionError, SERVER_NAME, ServerExit,
    WATCHED_FILE_GLOBS, WATCHED_FILES_REGISTRATION_ID,
};
pub use crate::open_document_overlay::OpenDocumentOverlay;
pub use crate::position_conversion::{
    LANGUAGE_SERVER_COLUMN_UNIT, byte_offset_at, byte_span_of, lsp_position, lsp_range,
};
pub use crate::published_diagnostics::{
    DIAGNOSTIC_SOURCE, NEEDS_REVIEW_FIX_KIND, RELATED_LOCATION_MESSAGE, REPORTED_THROUGH_MESSAGE,
};
pub use crate::remote_document_files::{RemoteDocumentFiles, WithoutRemoteDocumentFiles};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::remote_document_files_in_directory::{
    RemoteDocumentFilesBelowTheProjectCache, RemoteDocumentFilesInDirectory,
};
pub use crate::rule_explanation::{
    RuleCodeDetail, RuleCodeFamilyListing, RuleCodeListing, RuleListing, RuleListingError,
    RulesListing, builtin_rule_listings, render_rule_listing, render_rules_listing,
    rule_explanation, rule_listings_of, rule_listings_with_plugin_rules, severity_name,
};
pub use crate::snapshot_analysis::{AnalysisSnapshot, CompletedAnalysis, analyze_snapshot};
