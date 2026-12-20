//! The MCP server: lifecycle, method dispatch and tool calls over JSON-RPC.
//!
//! Supported: `initialize` (protocol version negotiation), `notifications/initialized`, `ping`,
//! `tools/list` and `tools/call`. `tools/list` and `tools/call` are refused until `initialize`
//! has been answered. A tool that fails returns a result with `isError: true` and the error
//! code in its text, so the model can correct itself; protocol problems are JSON-RPC errors.

use std::io;

use atlas_core::{err, Result};

use crate::docs_tools::{ToolOutput, ToolSet};
use crate::errors::{BAD_MESSAGE, JSON_LIMIT, JSON_SYNTAX, UNKNOWN_TOOL};
use crate::json_util::{obj, text};
use crate::rpc::{
    encode, failure, message_error, parse_incoming, success, Incoming, RpcError, INVALID_PARAMS,
    INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR,
};
use crate::transport::{Frame, Transport};
use crate::Json;

/// What the audit log names a message refused before it had a method.
const MESSAGE: &str = "(message)"; // fixed: the audit name of a refused message

/// Checks that `tools` lists a tool named `name` (a host that forwards calls checks a name before
/// it routes the call; `tools/call` answers an unknown name with the same code).
///
/// # Errors
/// `ATL-MCP-0011` when no tool has that name.
pub fn check_tool<T: ToolSet>(tools: &T, name: &str) -> Result<()> {
    if tools.specs().iter().any(|spec| spec.name == name) {
        Ok(())
    } else {
        Err(err!(UNKNOWN_TOOL, name = name))
    }
}

/// The name this server gives in `initialize`. It names the engine, not just "atlas", because a
/// person may have several Atlas MCP servers (owner rule, 2026-11-28).
pub const SERVER_NAME: &str = "atlas-engine";

/// The newest protocol revision this server speaks.
pub const LATEST_PROTOCOL: &str = "2025-06-18";
/// Every revision this server accepts, newest first.
const PROTOCOLS: [&str; 3] = [LATEST_PROTOCOL, "2025-03-26", "2024-11-05"];
/// Largest tool result, in bytes of text.
// fixed: safety limit of the read-only docs server, not a project setting
pub const MAX_RESULT_BYTES: usize = 1 << 20;

/// One MCP session over a set of tools.
pub struct Server<T> {
    tools: T,
    initialized: bool,
}

fn invalid_params(message: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, message)
}

/// The object of a request that requires parameters.
fn required_object(params: Option<&Json>) -> Result<&Json, RpcError> {
    match params {
        Some(p @ Json::Object(_)) => Ok(p),
        _ => Err(invalid_params("params must be an object")),
    }
}

fn tool_result(output: &ToolOutput, is_error: bool) -> Json {
    let mut fields = vec![(
        "content",
        Json::Array(vec![obj(vec![
            ("type", text("text")),
            ("text", text(output.text.clone())),
        ])]),
    )];
    if let Some(structured) = &output.structured {
        fields.push(("structuredContent", structured.clone()));
    }
    fields.push(("isError", Json::Bool(is_error)));
    obj(fields)
}

fn error_result(message: String) -> Json {
    tool_result(
        &ToolOutput {
            text: message,
            structured: None,
            is_error: true,
        },
        true,
    )
}

impl<T: ToolSet> Server<T> {
    /// The tools of this session.
    #[must_use]
    pub fn tools(&self) -> &T {
        &self.tools
    }

    /// A new session that has not been initialized yet.
    #[must_use]
    pub fn new(tools: T) -> Self {
        Self {
            tools,
            initialized: false,
        }
    }

    /// Handles one frame; `None` when nothing is to be sent back.
    pub fn handle_frame(&mut self, frame: Frame) -> Option<String> {
        match frame {
            Frame::Message(line) => self.handle_line(&line),
            Frame::Oversized => {
                self.tools.refused(MESSAGE, JSON_LIMIT.code);
                Some(encode(
                    &failure(
                        None,
                        &RpcError::new(INVALID_REQUEST, "Message exceeds the size limit"),
                    ),
                    None,
                ))
            }
            Frame::NotUtf8 => {
                self.tools.refused(MESSAGE, JSON_SYNTAX.code);
                Some(encode(
                    &failure(
                        None,
                        &RpcError::new(PARSE_ERROR, "Parse error: the message is not valid UTF-8"),
                    ),
                    None,
                ))
            }
        }
    }

    /// Handles one line of input; `None` for blank lines, notifications and replies.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        match parse_incoming(line) {
            Err(rejection) => {
                let code = message_error(line).map_or(BAD_MESSAGE.code, |e| e.code());
                self.tools.refused(MESSAGE, code);
                Some(encode(
                    &failure(rejection.id.as_ref(), &rejection.error),
                    rejection.id.as_ref(),
                ))
            }
            Ok(Incoming::Reply | Incoming::Notification { .. }) => None,
            Ok(Incoming::Request { id, method, params }) => {
                let response = match self.dispatch(&method, params.as_ref()) {
                    Ok(result) => success(&id, result),
                    Err(error) => failure(Some(&id), &error),
                };
                Some(encode(&response, Some(&id)))
            }
        }
    }

    fn dispatch(&mut self, method: &str, params: Option<&Json>) -> Result<Json, RpcError> {
        match method {
            "initialize" => self.initialize(params),
            "ping" => Ok(obj(vec![])),
            "tools/list" | "tools/call" if !self.initialized => Err(RpcError::new(
                INVALID_REQUEST,
                "The server is not initialized; send initialize first",
            )),
            "tools/list" => self.list_tools(params),
            "tools/call" => self.call_tool(params),
            other => {
                self.tools.refused(other, BAD_MESSAGE.code);
                Err(RpcError::new(
                    METHOD_NOT_FOUND,
                    format!("Method not found: {other}"),
                ))
            }
        }
    }

    fn initialize(&mut self, params: Option<&Json>) -> Result<Json, RpcError> {
        let params = required_object(params)?;
        let Some(Json::Str(asked)) = params.get("protocolVersion") else {
            return Err(invalid_params("protocolVersion must be a string"));
        };
        let version = PROTOCOLS
            .iter()
            .find(|v| **v == asked)
            .copied()
            .unwrap_or(LATEST_PROTOCOL);
        let info = params.get("clientInfo");
        let field = |name: &str| match info.and_then(|c| c.get(name)) {
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => None,
        };
        if field("name").is_some() || field("clientId").is_some() {
            self.tools
                .connected(field("name").unwrap_or(""), field("clientId"));
        }
        self.initialized = true;
        Ok(obj(vec![
            ("protocolVersion", text(version)),
            (
                "capabilities",
                obj(vec![(
                    "tools",
                    obj(vec![("listChanged", Json::Bool(false))]),
                )]),
            ),
            (
                "serverInfo",
                obj(vec![
                    ("name", text(SERVER_NAME)),
                    ("version", text(env!("CARGO_PKG_VERSION"))),
                ]),
            ),
            ("instructions", text(self.tools.instructions())),
        ]))
    }

    fn list_tools(&self, params: Option<&Json>) -> Result<Json, RpcError> {
        if matches!(params, Some(p) if !matches!(p, Json::Object(_))) {
            return Err(invalid_params("params must be an object"));
        }
        let tools = self
            .tools
            .specs()
            .iter()
            .map(crate::docs_tools::ToolSpec::to_json)
            .collect();
        Ok(obj(vec![("tools", Json::Array(tools))]))
    }

    fn call_tool(&self, params: Option<&Json>) -> Result<Json, RpcError> {
        let params = required_object(params)?;
        let Some(Json::Str(name)) = params.get("name") else {
            return Err(invalid_params("name must be a string"));
        };
        let empty = Json::Object(Vec::new());
        let args = match params.get("arguments") {
            None => &empty,
            Some(a @ Json::Object(_)) => a,
            Some(_) => return Err(invalid_params("arguments must be an object")),
        };
        let Some(outcome) = self.tools.call(name, args) else {
            self.tools.refused(name, UNKNOWN_TOOL.code);
            return Err(invalid_params(format!("Unknown tool: {name}"))
                .with_data(obj(vec![("atlas", text(UNKNOWN_TOOL.code.to_string()))])));
        };
        Ok(match outcome {
            Ok(output) if output.text.len() > MAX_RESULT_BYTES => error_result(format!(
                "The result is larger than {MAX_RESULT_BYTES} bytes; ask for less (a line range, a smaller limit)"
            )),
            Ok(output) => tool_result(&output, output.is_error),
            // A coded error is data for the client, as a command's refusal is (code, message,
            // hints in `structuredContent`).
            Err(error) => tool_result(&ToolOutput::from_error(&error, Vec::new()), true),
        })
    }
}

/// Runs a session: reads frames until the input ends and answers each one.
///
/// # Errors
/// An I/O error of the transport.
pub fn serve<T: ToolSet, X: Transport>(
    server: &mut Server<T>,
    transport: &mut X,
) -> io::Result<()> {
    while let Some(frame) = transport.read_frame()? {
        if let Some(reply) = server.handle_frame(frame) {
            transport.write_line(&reply)?;
        }
    }
    Ok(())
}
