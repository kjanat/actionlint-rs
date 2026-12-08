mod discovered_project;
mod discovery;
mod document_classification;

pub use crate::discovered_project::{DiscoveredDocument, DiscoveredProject};
pub use crate::discovery::{
    DiscoveryError, discover_directory, discover_directory_selecting, discover_files,
};
pub use crate::document_classification::{
    classify_discovered_file, classify_named_file, location_name,
};
