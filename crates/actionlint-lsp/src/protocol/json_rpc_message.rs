use std::fmt;

use serde::Deserialize;
use serde::Serialize;

const JSON_RPC_VERSION: &str = "2.0";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i32),
    Text(String),
}

impl fmt::Display for RequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => number.fmt(formatter),
            Self::Text(text) => write!(formatter, "{text:?}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub id: RequestId,
    pub method: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcNotification {
    pub method: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ResponseOutcome {
    #[serde(rename = "result")]
    Result(serde_json::Value),
    #[serde(rename = "error")]
    Error(ResponseError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub id: RequestId,
    #[serde(flatten)]
    pub outcome: ResponseOutcome,
}

/// A message of JSON-RPC 2.0 as the Language Server Protocol frames it.
///
/// - [Base protocol][base-protocol]
///
/// [base-protocol]: https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#baseProtocol
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JsonRpcMessage {
    Request(JsonRpcRequest),
    Response(JsonRpcResponse),
    Notification(JsonRpcNotification),
}

#[derive(Serialize)]
struct VersionedJsonRpcMessage<'message> {
    jsonrpc: &'static str,
    #[serde(flatten)]
    message: &'message JsonRpcMessage,
}

impl JsonRpcMessage {
    pub fn from_json_text(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn to_json_text(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&VersionedJsonRpcMessage {
            jsonrpc: JSON_RPC_VERSION,
            message: self,
        })
    }
}

/// The error codes of JSON-RPC and of the Language Server Protocol that this server answers with.
///
/// - [Error codes][error-codes]
///
/// [error-codes]: https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#errorCodes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonRpcErrorCode {
    InvalidRequest = -32600,
    MethodNotFound = -32601,
    InvalidParams = -32602,
    ServerNotInitialized = -32002,
    RequestCancelled = -32800,
    ContentModified = -32801,
    RequestFailed = -32803,
}

impl JsonRpcErrorCode {
    pub fn number(self) -> i32 {
        self as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_read_and_write_json_rpc_wire_form() {
        let read = |text: &str| JsonRpcMessage::from_json_text(text).unwrap();
        similar_asserts::assert_eq!(
            actual: read(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#),
            expected: JsonRpcMessage::Request(JsonRpcRequest {
                id: RequestId::Number(3),
                method: "shutdown".to_owned(),
                params: serde_json::Value::Null,
            })
        );
        similar_asserts::assert_eq!(
            actual: read(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#),
            expected: JsonRpcMessage::Notification(JsonRpcNotification {
                method: "exit".to_owned(),
                params: serde_json::Value::Null,
            })
        );
        similar_asserts::assert_eq!(
            actual: read(r#"{"jsonrpc":"2.0","id":"a","result":null}"#),
            expected: JsonRpcMessage::Response(JsonRpcResponse {
                id: RequestId::Text("a".to_owned()),
                outcome: ResponseOutcome::Result(serde_json::Value::Null),
            })
        );
        let failed = JsonRpcMessage::Response(JsonRpcResponse {
            id: RequestId::Number(7),
            outcome: ResponseOutcome::Error(ResponseError {
                code: JsonRpcErrorCode::MethodNotFound.number(),
                message: "unknown".to_owned(),
                data: None,
            }),
        });
        similar_asserts::assert_eq!(
            actual: serde_json::from_str::<serde_json::Value>(&failed.to_json_text().unwrap()).unwrap(),
            expected: json!({ "jsonrpc": "2.0", "id": 7, "error": { "code": -32601, "message": "unknown" } })
        );
        assert!(JsonRpcMessage::from_json_text(r#"{"jsonrpc":"2.0"}"#).is_err());
        similar_asserts::assert_eq!(actual: RequestId::Number(4).to_string(), expected: "4");
        similar_asserts::assert_eq!(actual: RequestId::Text("4".to_owned()).to_string(), expected: r#""4""#);
    }
}
