mod check_of_in_memory_files;
mod remote_data_retrieved_by_the_caller;

pub use crate::in_memory_check::check_of_in_memory_files::{
    InMemoryCheckError, InMemoryFile, InMemoryFilePathProblem, check_in_memory_files,
    check_in_memory_files_assessed_on,
};
pub use crate::in_memory_check::remote_data_retrieved_by_the_caller::{
    CheckWithRemoteDataRetrievedByTheCaller, RemoteDataRetrievedByTheCaller, RemoteRequest,
    RetrievedCommitOfRevision, RetrievedRemoteData, RetrievedRemoteDataByRequest,
    RetrievedTextOfFile, check_in_memory_files_with_remote_data_retrieved_by_the_caller,
};
