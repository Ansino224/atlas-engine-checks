//! JSON-RPC 2.0 messages with strict limits.
//!
//! Decision on batches: MCP revision 2025-06-18 removed JSON-RPC batching, and a server that
//! answers a batch needs unbounded buffering, so a top-level array is refused with `-32600`
//! and a message that says so. Replies sent by the client to server requests are recognised and
//! ignored (this server sends no requests).

use atlas_core::{err, AtlasError};

use crate::errors::{BAD_MESSAGE, JSON_SYNTAX};
use crate::json_util::{obj, text};
use crate::{parse_with, write, Json, JsonLimits};

/// Invalid JSON was received.
// fixed: JSON-RPC 2.0 error code
pub const PARSE_ERROR: i64 = -32700;
/// The message is not a valid request object.
// fixed: JSON-RPC 2.0 error code
pub const INVALID_REQUEST: i64 = -32600;
/// The method does not exist.
// fixed: JSON-RPC 2.0 error code
pub const METHOD_NOT_FOUND: i64 = -32601;
/// The parameters are invalid.
// fixed: JSON-RPC 2.0 error code
pub const INVALID_PARAMS: i64 = -32602;
/// Internal error of the server.
// fixed: JSON-RPC 2.0 error code
pub const INTERNAL_ERROR: i64 = -32603;

/// Limits applied to every incoming message.
#[must_use]
pub fn request_limits() -> JsonLimits {
    JsonLimits {
        max_depth: 32,
        max_items: 10_000,
        max_string: 256 << 10,
        max_number: 64,
        max_bytes: 1 << 20,
    }
}

/// Identifier of a request: a number or a string (`null` is refused, as MCP requires).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Id {
    /// Integer id.
    Int(i64),
    /// Text id.
    Str(String),
}

impl Id {
    fn to_json(&self) -> Json {
        match self {
            Self::Int(n) => Json::Int(*n),
            Self::Str(s) => Json::Str(s.clone()),
        }
    }
}

/// A well-formed incoming message.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// A call that expects a response.
    Request {
        /// Id to echo.
        id: Id,
        /// Method name.
        method: String,
        /// Parameters, if sent.
        params: Option<Json>,
    },
    /// A call with no response.
    Notification {
        /// Method name.
        method: String,
        /// Parameters, if sent.
        params: Option<Json>,
    },
    /// A result or error sent by the client; ignored.
    Reply,
}

/// The error object of a response.
#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    /// Numeric code (`-32700` and friends).
    pub code: i64,
    /// Short description.
    pub message: String,
    /// Extra structured detail.
    pub data: Option<Json>,
}

impl RpcError {
    /// An error without extra data.
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// Adds structured detail.
    #[must_use]
    pub fn with_data(mut self, data: Json) -> Self {
        self.data = Some(data);
        self
    }
}

/// A message that cannot be processed, with the id to answer to when it could be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Rejection {
    /// Id of the request, when it was valid.
    pub id: Option<Id>,
    /// What to answer.
    pub error: RpcError,
}

fn reject(id: Option<Id>, code: i64, message: &str) -> Rejection {
    Rejection {
        id,
        error: RpcError::new(code, message),
    }
}

fn read_id(value: &Json) -> Option<Id> {
    match value {
        Json::Int(n) => Some(Id::Int(*n)),
        Json::Str(s) => Some(Id::Str(s.clone())),
        _ => None,
    }
}

fn from_parse_error(error: &AtlasError) -> Rejection {
    let (code, message) = if error.code() == JSON_SYNTAX.code {
        (PARSE_ERROR, "Parse error")
    } else {
        (INVALID_REQUEST, "Message exceeds a limit")
    };
    Rejection {
        id: None,
        error: RpcError::new(code, message).with_data(obj(vec![
            ("atlas", text(error.code().to_string())),
            ("detail", text(error.to_string())),
        ])),
    }
}

/// Reads one message.
///
/// # Errors
/// A [`Rejection`] with `-32700` for invalid JSON and `-32600` for anything that is valid JSON
/// but not a single valid JSON-RPC 2.0 message within the limits.
pub fn parse_incoming(line: &str) -> Result<Incoming, Rejection> {
    let value = parse_with(line, &request_limits()).map_err(|e| from_parse_error(&e))?;
    if matches!(value, Json::Array(_)) {
        return Err(reject(
            None,
            INVALID_REQUEST,
            "Batch requests are not supported; send one message per line",
        ));
    }
    if !matches!(value, Json::Object(_)) {
        return Err(reject(None, INVALID_REQUEST, "Invalid Request"));
    }
    let id_field = value.get("id");
    let id = id_field.and_then(read_id);
    if value.get("jsonrpc") != Some(&Json::Str("2.0".into())) {
        return Err(reject(id, INVALID_REQUEST, "jsonrpc must be \"2.0\""));
    }
    let Some(method) = value.get("method") else {
        let is_reply = value.get("result").is_some() || value.get("error").is_some();
        return if is_reply && id.is_some() {
            Ok(Incoming::Reply)
        } else {
            Err(reject(id, INVALID_REQUEST, "Missing method"))
        };
    };
    let Json::Str(method) = method else {
        return Err(reject(id, INVALID_REQUEST, "method must be a string"));
    };
    if method.is_empty() {
        return Err(reject(id, INVALID_REQUEST, "method must not be empty"));
    }
    let params = value.get("params").cloned();
    if !matches!(params, None | Some(Json::Array(_) | Json::Object(_))) {
        return Err(reject(
            id,
            INVALID_REQUEST,
            "params must be an array or object",
        ));
    }
    match (id_field, id) {
        (None, _) => Ok(Incoming::Notification {
            method: method.clone(),
            params,
        }),
        (Some(_), Some(id)) => Ok(Incoming::Request {
            id,
            method: method.clone(),
            params,
        }),
        (Some(_), None) => Err(reject(
            None,
            INVALID_REQUEST,
            "id must be a number or a string",
        )),
    }
}

/// The coded error of a line [`parse_incoming`] refuses, for the audit log: the JSON error
/// (`ATL-MCP-0001` syntax, `0002` a limit) or `ATL-MCP-0010` naming why it is not one request;
/// `None` when the line is accepted.
#[must_use]
pub fn message_error(line: &str) -> Option<AtlasError> {
    if let Err(error) = parse_with(line, &request_limits()) {
        return Some(error);
    }
    parse_incoming(line)
        .err()
        .map(|r| err!(BAD_MESSAGE, why = r.error.message))
}

/// A success response.
#[must_use]
pub fn success(id: &Id, result: Json) -> Json {
    obj(vec![
        ("jsonrpc", text("2.0")),
        ("id", id.to_json()),
        ("result", result),
    ])
}

/// An error response; the id is `null` when the request could not be read.
#[must_use]
pub fn failure(id: Option<&Id>, error: &RpcError) -> Json {
    let mut body = vec![
        ("code", Json::Int(error.code)),
        ("message", text(error.message.clone())),
    ];
    if let Some(data) = &error.data {
        body.push(("data", data.clone()));
    }
    obj(vec![
        ("jsonrpc", text("2.0")),
        ("id", id.map_or(Json::Null, Id::to_json)),
        ("error", obj(body)),
    ])
}

/// Writes a response as one line; a value JSON cannot hold becomes an internal error.
#[must_use]
pub fn encode(response: &Json, id: Option<&Id>) -> String {
    write(response).unwrap_or_else(|_| {
        let e = RpcError::new(INTERNAL_ERROR, "Response cannot be encoded as JSON");
        write(&failure(id, &e)).unwrap_or_default()
    })
}
