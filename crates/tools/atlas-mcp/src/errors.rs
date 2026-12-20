//! Error registry for the `MCP` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    JSON_SYNTAX = "MCP", 1, Content, Error, "Invalid JSON at byte {at}: {what}", "The message is not valid JSON; check commas, quotes and escapes.";
    JSON_LIMIT = "MCP", 2, Content, Error, "The JSON exceeds the limit for {what} ({limit})", "The message is larger or deeper than allowed and was refused to protect the process.";
    JSON_UNREPRESENTABLE = "MCP", 3, Usage, Error, "The number {value} cannot be written as JSON", "JSON has no NaN or infinity; use a finite number or null.";
    DOC_PATH = "MCP", 4, Usage, Error, "The documentation path {path} is not allowed: {why}", "Use a relative path with forward slashes inside the documentation folder, for example modules/atlas-mcp.md; absolute paths, `..`, links and non-Markdown files are refused.";
    DOC_NOT_FOUND = "MCP", 5, Usage, Error, "No documentation matches {what}", "List the documents with docs.list or search with docs.search, then pass the path or id they return.";
    DOC_IO = "MCP", 6, Environment, Error, "Cannot read the documentation at {path}: {detail}", "Check that the documentation folder exists and can be read by the user running the server.";
    TOOL_ARGUMENT = "MCP", 7, Usage, Error, "Invalid argument {name}: {why}", "Fix the argument named in the message; docs.* tools list their arguments in tools/list.";
    PROJECT_FOLDER = "MCP", 8, Usage, Error, "The folder {path} is not an Atlas project: {why}", "Pass the folder that holds project.atl, for example one made with atlas new.";
    OTHER_PROJECT = "MCP", 9, Usage, Error, "project.open can only open the project this server serves, not {path}", "Pass the path . or the folder given to --project; start another server for another project.";
    BAD_MESSAGE = "MCP", 10, Content, Error, "The message is not a valid JSON-RPC request: {why}", "Send one JSON object with jsonrpc 2.0, an id, a method and object params; batches are refused.";
    UNKNOWN_TOOL = "MCP", 11, Usage, Error, "No tool is named `{name}`", "List the tools with tools/list and call one of the names it returns.";
    BAD_FEEDBACK = "MCP", 12, Usage, Error, "The feedback is not valid at `{field}`: {reason}", "Give kind (bug, idea, missing or praise), a one-line title of 1 to 120 characters and a Markdown body of at most 6 KB.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
