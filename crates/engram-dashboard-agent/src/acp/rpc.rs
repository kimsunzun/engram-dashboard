//! JSON-RPC 2.0 over newline-delimited JSON — the ACP transport framing.
//!
//! One message per line in both directions. [`LineSplitter`] cuts the agent's stdout into lines under a byte cap,
//!   [`parse_line`] sorts one line into a request, a notification or a response, and the `*_line` writers build ours.
//! Batches are not part of ACP and read as not JSON-RPC. Pure: logging what a bad line was is the caller's job.
//! This file names nothing outside `acp/` (only `acp/debug.rs` and `acp/schema.rs`): the fake ACP agent bin compiles it by `#[path]`.
// ADR-0475

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Len, MethodName, Shape};

/// The most bytes one line may hold. Without a cap, a peer that never writes a newline takes memory through one buffer.
pub(crate) const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// The answer to an agent → client request we do not serve, sent at once: a dropped request stalls the peer.
pub(crate) const METHOD_NOT_FOUND: i64 = -32601;

/// The answer to a request whose id we can read but whose shape is not JSON-RPC ([`LineError::MalformedRequest`]).
pub(crate) const INVALID_REQUEST: i64 = -32600;

const VERSION: &str = "2.0";

/// A request id. JSON-RPC allows a number, a string or (discouraged) `null`; a response carries back the id of its
///   request as it was sent.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Id {
    Number(i64),
    Text(String),
    Null,
}

/// A string id is the peer's text, so it prints as its length.
impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) => write!(f, "number({n})"),
            Self::Text(s) => write!(f, "text(len={})", s.len()),
            Self::Null => write!(f, "null"),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RpcError {
    pub(crate) code: i64,
    pub(crate) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) data: Option<Value>,
}

impl RpcError {
    pub(crate) fn method_not_found() -> Self {
        Self {
            code: METHOD_NOT_FOUND,
            message: "Method not found".to_owned(),
            data: None,
        }
    }

    pub(crate) fn invalid_request() -> Self {
        Self {
            code: INVALID_REQUEST,
            message: "Invalid Request".to_owned(),
            data: None,
        }
    }
}

impl fmt::Debug for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcError")
            .field("code", &self.code)
            .field("message", &Len(self.message.len()))
            .field("data", &self.data.as_ref().map(Shape))
            .finish()
    }
}

/// One message from the peer.
#[derive(Clone, PartialEq)]
pub(crate) enum Inbound {
    /// Needs exactly one response with the same `id`. `params` is `Null` when absent, else an object or an array.
    Request {
        id: Id,
        method: String,
        params: Value,
    },
    /// No `id` member: no response.
    Notification { method: String, params: Value },
    /// `id` is [`Id::Null`] when the peer answered an error about a request it could not read.
    Response {
        id: Id,
        outcome: Result<Value, RpcError>,
    },
}

impl fmt::Debug for Inbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request { id, method, params } => f
                .debug_struct("Request")
                .field("id", id)
                .field("method", &MethodName(method))
                .field("params", &Shape(params))
                .finish(),
            Self::Notification { method, params } => f
                .debug_struct("Notification")
                .field("method", &MethodName(method))
                .field("params", &Shape(params))
                .finish(),
            Self::Response { id, outcome } => f
                .debug_struct("Response")
                .field("id", id)
                .field("outcome", &outcome.as_ref().map(Shape))
                .finish(),
        }
    }
}

/// Why a line is not a usable message. No variant carries line content — a line can hold a secret.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum LineError {
    NotJson {
        column: usize,
    },
    NotJsonRpc(&'static str),
    /// A request whose id reads but whose rest is not JSON-RPC — answer it with [`RpcError::invalid_request`] at `id`.
    MalformedRequest {
        id: Id,
        why: &'static str,
    },
    /// A response whose id reads but whose rest is not JSON-RPC — the request waiting on `id` fails.
    MalformedResponse {
        id: Id,
        why: &'static str,
    },
}

impl fmt::Debug for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson { column } => f.debug_struct("NotJson").field("column", column).finish(),
            Self::NotJsonRpc(why) => f.debug_tuple("NotJsonRpc").field(why).finish(),
            Self::MalformedRequest { id, why } => f
                .debug_struct("MalformedRequest")
                .field("id", id)
                .field("why", why)
                .finish(),
            Self::MalformedResponse { id, why } => f
                .debug_struct("MalformedResponse")
                .field("id", id)
                .field("why", why)
                .finish(),
        }
    }
}

/// Reads one line (without its newline). `None` = a blank line, which NDJSON allows and which carries nothing.
pub(crate) fn parse_line(line: &[u8]) -> Option<Result<Inbound, LineError>> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(match serde_json::from_slice::<Value>(line) {
        Ok(value) => classify(value),
        Err(e) => Err(LineError::NotJson { column: e.column() }),
    })
}

fn classify(value: Value) -> Result<Inbound, LineError> {
    let Value::Object(mut message) = value else {
        return Err(LineError::NotJsonRpc("not an object"));
    };
    if message.get("jsonrpc").and_then(Value::as_str) != Some(VERSION) {
        return Err(LineError::NotJsonRpc("jsonrpc is not \"2.0\""));
    }
    let id = message.remove("id").map(parse_id).transpose()?;
    match message.remove("method") {
        Some(Value::String(method)) => {
            let params = message.remove("params");
            let params_ok = matches!(params, None | Some(Value::Object(_) | Value::Array(_)));
            let params = params.unwrap_or(Value::Null);
            match (id, params_ok) {
                (None, true) => Ok(Inbound::Notification { method, params }),
                (None, false) => Err(LineError::NotJsonRpc(
                    "params is neither an object nor an array",
                )),
                (Some(id), true) => Ok(Inbound::Request { id, method, params }),
                (Some(id), false) => Err(LineError::MalformedRequest {
                    id,
                    why: "params is neither an object nor an array",
                }),
            }
        }
        Some(_) => Err(match id {
            Some(id) => LineError::MalformedRequest {
                id,
                why: "method is not a string",
            },
            None => LineError::NotJsonRpc("method is not a string"),
        }),
        None => {
            let Some(id) = id else {
                return Err(LineError::NotJsonRpc("neither method nor id"));
            };
            let outcome = match (message.remove("result"), message.remove("error")) {
                (Some(result), None) => Ok(result),
                (None, Some(error)) => match serde_json::from_value::<RpcError>(error) {
                    Ok(error) => Err(error),
                    Err(_) => {
                        return Err(LineError::MalformedResponse {
                            id,
                            why: "malformed error object",
                        })
                    }
                },
                _ => {
                    return Err(LineError::MalformedResponse {
                        id,
                        why: "response needs exactly one of result and error",
                    })
                }
            };
            Ok(Inbound::Response { id, outcome })
        }
    }
}

/// An id that cannot be read leaves nothing to answer or correlate, so the line is not JSON-RPC.
fn parse_id(id: Value) -> Result<Id, LineError> {
    match id {
        Value::Null => Ok(Id::Null),
        Value::Number(n) => n
            .as_i64()
            .map(Id::Number)
            .ok_or(LineError::NotJsonRpc("id is not an integer")),
        Value::String(s) => Ok(Id::Text(s)),
        _ => Err(LineError::NotJsonRpc("id is neither a number nor a string")),
    }
}

pub(crate) fn request_line<P: Serialize>(
    id: &Id,
    method: &str,
    params: &P,
) -> Result<Vec<u8>, serde_json::Error> {
    line(
        serde_json::json!({ "jsonrpc": VERSION, "id": id, "method": method, "params": to_value(params)? }),
    )
}

pub(crate) fn notification_line<P: Serialize>(
    method: &str,
    params: &P,
) -> Result<Vec<u8>, serde_json::Error> {
    line(serde_json::json!({ "jsonrpc": VERSION, "method": method, "params": to_value(params)? }))
}

pub(crate) fn response_line<R: Serialize>(
    id: &Id,
    result: &R,
) -> Result<Vec<u8>, serde_json::Error> {
    line(serde_json::json!({ "jsonrpc": VERSION, "id": id, "result": to_value(result)? }))
}

pub(crate) fn error_line(id: &Id, error: &RpcError) -> Result<Vec<u8>, serde_json::Error> {
    line(serde_json::json!({ "jsonrpc": VERSION, "id": id, "error": error }))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, serde_json::Error> {
    serde_json::to_value(value)
}

/// serde_json escapes control characters inside strings, so the line holds no newline but the last.
fn line(message: Value) -> Result<Vec<u8>, serde_json::Error> {
    let mut out = serde_json::to_vec(&message)?;
    out.push(b'\n');
    Ok(out)
}

/// What [`LineSplitter::feed`] hands out.
#[derive(PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    /// A whole line, without its newline.
    Line(&'a [u8]),
    /// A line over [`MAX_LINE_BYTES`] was dropped; `bytes` = what had arrived of it when it was cut.
    Overflow { bytes: usize },
}

impl fmt::Debug for Piece<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Line(line) => f.debug_tuple("Line").field(&Len(line.len())).finish(),
            Self::Overflow { bytes } => f.debug_struct("Overflow").field("bytes", bytes).finish(),
        }
    }
}

/// Cuts arbitrary chunks into lines without reading them as UTF-8 first — a newline byte cannot occur inside a UTF-8
///   sequence, so a byte search is safe on chunks cut anywhere.
#[derive(Default)]
pub(crate) struct LineSplitter {
    buf: Vec<u8>,
    /// Dropping the rest of an over-cap line up to its newline: emptying only the buffer would read that rest as a new line.
    discarding: bool,
}

impl fmt::Debug for LineSplitter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LineSplitter")
            .field("buf", &Len(self.buf.len()))
            .field("discarding", &self.discarding)
            .finish()
    }
}

impl LineSplitter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn feed(&mut self, chunk: &[u8], mut on_piece: impl FnMut(Piece<'_>)) {
        let mut rest = chunk;
        if self.discarding {
            match rest.iter().position(|&b| b == b'\n') {
                Some(nl) => {
                    self.discarding = false;
                    rest = &rest[nl + 1..];
                }
                None => return,
            }
        }
        while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            let head = &rest[..nl];
            rest = &rest[nl + 1..];
            if self.buf.is_empty() {
                if head.len() > MAX_LINE_BYTES {
                    on_piece(Piece::Overflow { bytes: head.len() });
                } else {
                    on_piece(Piece::Line(head));
                }
            } else {
                let mut line = std::mem::take(&mut self.buf);
                if line.len() + head.len() > MAX_LINE_BYTES {
                    on_piece(Piece::Overflow {
                        bytes: line.len() + head.len(),
                    });
                } else {
                    line.extend_from_slice(head);
                    on_piece(Piece::Line(&line));
                }
            }
        }
        if !rest.is_empty() {
            if self.buf.len() + rest.len() > MAX_LINE_BYTES {
                on_piece(Piece::Overflow {
                    bytes: self.buf.len() + rest.len(),
                });
                self.buf = Vec::new();
                self.discarding = true;
            } else {
                self.buf.extend_from_slice(rest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;
    use crate::acp::{fixtures, MARKER};

    fn parse(text: &str) -> Result<Inbound, LineError> {
        parse_line(text.as_bytes()).expect("not blank")
    }

    fn not_rpc(text: &str) -> &'static str {
        match parse(text) {
            Err(LineError::NotJsonRpc(why)) => why,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn a_response_finds_its_request_by_number_or_string_id() {
        let mut waiting: HashMap<Id, &str> = HashMap::new();
        for (id, method) in [
            (Id::Number(7), "session/prompt"),
            (Id::Text("ab-1".to_owned()), "session/new"),
        ] {
            let line = request_line(&id, method, &json!({ "sessionId": "s" })).unwrap();
            let Ok(Inbound::Request { id: sent, .. }) =
                parse_line(line.strip_suffix(b"\n").unwrap()).unwrap()
            else {
                panic!("our own line reads back as a request");
            };
            assert_eq!(sent, id);
            waiting.insert(id, method);
        }
        let Ok(Inbound::Response { id, outcome }) =
            parse(r#"{"jsonrpc":"2.0","id":7,"result":{"stopReason":"end_turn"}}"#)
        else {
            panic!("a response");
        };
        assert_eq!(waiting.remove(&id), Some("session/prompt"));
        assert_eq!(outcome, Ok(json!({ "stopReason": "end_turn" })));
        let Ok(Inbound::Response { id, .. }) =
            parse(r#"{"jsonrpc":"2.0","id":"ab-1","result":null}"#)
        else {
            panic!("a response");
        };
        assert_eq!(waiting.remove(&id), Some("session/new"));
        assert_ne!(
            Id::Number(7),
            Id::Text("7".to_owned()),
            "a number id and its string are different ids"
        );
    }

    #[test]
    fn requests_notifications_and_responses_are_told_apart() {
        assert_eq!(
            parse(
                r#"{"jsonrpc":"2.0","id":3,"method":"session/request_permission","params":{"a":1}}"#
            ),
            Ok(Inbound::Request {
                id: Id::Number(3),
                method: "session/request_permission".to_owned(),
                params: json!({ "a": 1 }),
            })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"session/update","params":{"b":2}}"#),
            Ok(Inbound::Notification {
                method: "session/update".to_owned(),
                params: json!({ "b": 2 }),
            })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"ping"}"#),
            Ok(Inbound::Notification {
                method: "ping".to_owned(),
                params: Value::Null,
            })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#),
            Ok(Inbound::Response {
                id: Id::Number(4),
                outcome: Ok(json!({})),
            })
        );
    }

    #[test]
    fn an_error_response_carries_its_error_object() {
        assert_eq!(
            parse(
                r#"{"jsonrpc":"2.0","id":5,"error":{"code":-32602,"message":"Invalid params","data":{"field":"systemPrompt"}}}"#
            ),
            Ok(Inbound::Response {
                id: Id::Number(5),
                outcome: Err(RpcError {
                    code: -32602,
                    message: "Invalid params".to_owned(),
                    data: Some(json!({ "field": "systemPrompt" })),
                }),
            })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#),
            Ok(Inbound::Response {
                id: Id::Null,
                outcome: Err(RpcError {
                    code: -32700,
                    message: "Parse error".to_owned(),
                    data: None,
                }),
            })
        );
    }

    #[test]
    fn a_line_that_is_not_json_is_not_json() {
        for line in [
            &b"not json"[..],
            b"{\"jsonrpc\":\"2.0\",",
            b"{\"a\":\"\xff\"}",
        ] {
            assert!(
                matches!(parse_line(line), Some(Err(LineError::NotJson { .. }))),
                "{line:?}"
            );
        }
    }

    #[test]
    fn json_that_is_not_a_jsonrpc_message_is_refused_with_its_reason() {
        assert_eq!(not_rpc("42"), "not an object");
        assert_eq!(
            not_rpc(r#"[{"jsonrpc":"2.0","method":"a"}]"#),
            "not an object"
        );
        assert_eq!(not_rpc(r#"{"method":"a"}"#), "jsonrpc is not \"2.0\"");
        assert_eq!(
            not_rpc(r#"{"jsonrpc":"1.0","method":"a"}"#),
            "jsonrpc is not \"2.0\""
        );
        assert_eq!(not_rpc(r#"{"jsonrpc":"2.0"}"#), "neither method nor id");
        assert_eq!(
            not_rpc(r#"{"jsonrpc":"2.0","method":7}"#),
            "method is not a string"
        );
        assert_eq!(
            not_rpc(r#"{"jsonrpc":"2.0","method":"a","params":true}"#),
            "params is neither an object nor an array"
        );
        assert_eq!(
            not_rpc(r#"{"jsonrpc":"2.0","id":1.5,"result":1}"#),
            "id is not an integer"
        );
        assert_eq!(
            not_rpc(r#"{"jsonrpc":"2.0","id":true,"result":1}"#),
            "id is neither a number nor a string"
        );
    }

    #[test]
    fn a_request_with_a_null_id_reads_and_its_answer_echoes_null() {
        let Ok(Inbound::Request { id, method, .. }) = parse(
            r#"{"jsonrpc":"2.0","id":null,"method":"session/request_permission","params":{}}"#,
        ) else {
            panic!("a request");
        };
        assert_eq!(
            (&id, method.as_str()),
            (&Id::Null, "session/request_permission")
        );
        let answer: Value =
            serde_json::from_slice(&error_line(&id, &RpcError::method_not_found()).unwrap())
                .unwrap();
        assert_eq!(answer["id"], Value::Null);
        assert!(answer.as_object().unwrap().contains_key("id"), "{answer}");
        let result: Value =
            serde_json::from_slice(&response_line(&id, &json!({})).unwrap()).unwrap();
        assert!(
            result.as_object().unwrap().contains_key("id") && result["id"].is_null(),
            "{result}"
        );
    }

    #[test]
    fn params_must_be_an_object_or_an_array_when_present() {
        for params in ["true", "1", "\"x\"", "null"] {
            let request = format!(r#"{{"jsonrpc":"2.0","id":2,"method":"m","params":{params}}}"#);
            assert_eq!(
                parse(&request),
                Err(LineError::MalformedRequest {
                    id: Id::Number(2),
                    why: "params is neither an object nor an array"
                }),
                "{request}"
            );
            let note = format!(r#"{{"jsonrpc":"2.0","method":"m","params":{params}}}"#);
            assert_eq!(
                not_rpc(&note),
                "params is neither an object nor an array",
                "{note}"
            );
        }
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":2,"method":"m","params":[1]}"#),
            Ok(Inbound::Request { .. })
        ));
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":"r","method":7}"#),
            Err(LineError::MalformedRequest {
                id: Id::Text("r".to_owned()),
                why: "method is not a string"
            })
        );
        assert_eq!(RpcError::invalid_request().code, -32600);
    }

    #[test]
    fn a_malformed_response_keeps_its_id_so_the_waiting_request_can_fail() {
        let malformed = |text: &str| match parse(text) {
            Err(LineError::MalformedResponse { id, why }) => (id, why),
            other => panic!("{text}: {other:?}"),
        };
        assert_eq!(
            malformed(r#"{"jsonrpc":"2.0","id":1}"#),
            (
                Id::Number(1),
                "response needs exactly one of result and error"
            )
        );
        assert_eq!(
            malformed(r#"{"jsonrpc":"2.0","id":"k","result":1,"error":{"code":1,"message":"x"}}"#),
            (
                Id::Text("k".to_owned()),
                "response needs exactly one of result and error"
            )
        );
        assert_eq!(
            malformed(r#"{"jsonrpc":"2.0","id":3,"error":{"code":1}}"#),
            (Id::Number(3), "malformed error object")
        );
        assert_eq!(
            malformed(r#"{"jsonrpc":"2.0","id":4,"error":{"code":1.5,"message":"x"}}"#),
            (Id::Number(4), "malformed error object")
        );
    }

    fn inbound(line: String) -> Inbound {
        parse(&line).unwrap()
    }

    fn line_error(line: String) -> LineError {
        parse(&line).unwrap_err()
    }

    fn partial_line() -> LineSplitter {
        let mut splitter = LineSplitter::new();
        splitter.feed(format!(r#"{{"partial":"{MARKER}"#).as_bytes(), |_| {});
        splitter
    }

    debug_hides_peer_data! {
        debug_hides_a_string_id: Id::Text(MARKER.to_owned());
        debug_hides_a_request: inbound(format!(
            r#"{{"jsonrpc":"2.0","id":"{MARKER}","method":"{MARKER}","params":{{"{MARKER}":"{MARKER}"}}}}"#
        ));
        debug_hides_a_notification: inbound(format!(
            r#"{{"jsonrpc":"2.0","method":"{MARKER}","params":["{MARKER}"]}}"#
        ));
        debug_hides_a_result: inbound(format!(
            r#"{{"jsonrpc":"2.0","id":"{MARKER}","result":{{"{MARKER}":"{MARKER}"}}}}"#
        ));
        debug_hides_an_error_response: inbound(format!(
            r#"{{"jsonrpc":"2.0","id":"{MARKER}","error":{{"code":-1,"message":"{MARKER}","data":"{MARKER}"}}}}"#
        ));
        debug_hides_an_rpc_error: RpcError {
            code: 1,
            message: MARKER.to_owned(),
            data: Some(json!({ MARKER: MARKER })),
        };
        debug_hides_a_malformed_request_id: line_error(format!(
            r#"{{"jsonrpc":"2.0","id":"{MARKER}","method":"{MARKER}","params":true}}"#
        ));
        debug_hides_a_malformed_response_id: line_error(format!(r#"{{"jsonrpc":"2.0","id":"{MARKER}"}}"#));
        debug_hides_a_line_piece: Piece::Line(MARKER.as_bytes());
        debug_hides_a_partial_line: partial_line();
    }

    #[test]
    fn a_line_piece_prints_its_length_only() {
        assert_eq!(
            format!("{:?}", Piece::Line(MARKER.as_bytes())),
            format!("Line(len={})", MARKER.len())
        );
        assert_eq!(
            format!("{:?}", Piece::Overflow { bytes: 7 }),
            "Overflow { bytes: 7 }"
        );
    }

    #[test]
    fn debug_shows_our_method_names_numeric_ids_and_sizes() {
        let request = format!(
            "{:?}",
            inbound(
                r#"{"jsonrpc":"2.0","id":4,"method":"session/request_permission","params":{}}"#
                    .to_owned()
            )
        );
        assert!(
            request.contains("session/request_permission") && request.contains("number(4)"),
            "{request}"
        );
        assert_eq!(format!("{:?}", Id::Text("abc".to_owned())), "text(len=3)");
        assert!(format!("{:?}", partial_line()).contains(&format!("len={}", 12 + MARKER.len())));
    }

    #[test]
    fn the_agents_permission_request_reads_as_a_request() {
        let line = fixtures::lines("claude/tool-refused.jsonl")
            .into_iter()
            .find(|l| !l.out && l.msg["method"] == "session/request_permission")
            .expect("the fixture holds a permission request");
        let bytes = serde_json::to_vec(&line.msg).unwrap();
        let Some(Ok(Inbound::Request { id, method, params })) = parse_line(&bytes) else {
            panic!("a request");
        };
        assert_eq!(
            (id, method.as_str()),
            (Id::Number(0), "session/request_permission")
        );
        assert_eq!(
            params["toolCall"]["toolCallId"],
            "toolu_01R3piuQdJeR1gr8M7FbYPQ7"
        );
    }

    #[test]
    fn blank_lines_carry_nothing_and_a_crlf_line_reads() {
        for blank in [&b""[..], b"\r", b"  \t"] {
            assert_eq!(parse_line(blank), None, "{blank:?}");
        }
        assert!(matches!(
            parse_line(b"{\"jsonrpc\":\"2.0\",\"method\":\"a\"}\r"),
            Some(Ok(Inbound::Notification { .. }))
        ));
    }

    #[test]
    fn our_lines_hold_one_newline_at_the_end() {
        let lines = [
            request_line(
                &Id::Number(1),
                "session/prompt",
                &json!({ "text": "a\nb\r\n" }),
            )
            .unwrap(),
            notification_line("session/cancel", &json!({ "sessionId": "s" })).unwrap(),
            response_line(
                &Id::Number(2),
                &json!({ "outcome": { "outcome": "cancelled" } }),
            )
            .unwrap(),
            error_line(&Id::Text("x".to_owned()), &RpcError::method_not_found()).unwrap(),
        ];
        for line in lines {
            assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1, "{line:?}");
            assert_eq!(line.last(), Some(&b'\n'));
        }
    }

    #[test]
    fn our_lines_read_back_as_what_they_are() {
        let note = notification_line("session/cancel", &json!({ "sessionId": "s" })).unwrap();
        assert_eq!(
            parse_line(&note),
            Some(Ok(Inbound::Notification {
                method: "session/cancel".to_owned(),
                params: json!({ "sessionId": "s" }),
            }))
        );
        let answer = response_line(
            &Id::Number(0),
            &json!({ "outcome": { "outcome": "cancelled" } }),
        )
        .unwrap();
        assert_eq!(
            parse_line(&answer),
            Some(Ok(Inbound::Response {
                id: Id::Number(0),
                outcome: Ok(json!({ "outcome": { "outcome": "cancelled" } })),
            }))
        );
        let refusal = error_line(&Id::Number(9), &RpcError::method_not_found()).unwrap();
        let Some(Ok(Inbound::Response {
            id,
            outcome: Err(error),
        })) = parse_line(&refusal)
        else {
            panic!("an error response");
        };
        assert_eq!((id, error.code), (Id::Number(9), METHOD_NOT_FOUND));
        assert_eq!(METHOD_NOT_FOUND, -32601);
    }

    fn split(splitter: &mut LineSplitter, chunk: &[u8]) -> Vec<Result<Vec<u8>, usize>> {
        let mut pieces = Vec::new();
        splitter.feed(chunk, |piece| {
            pieces.push(match piece {
                Piece::Line(line) => Ok(line.to_vec()),
                Piece::Overflow { bytes } => Err(bytes),
            })
        });
        pieces
    }

    #[test]
    fn the_splitter_joins_lines_across_chunks() {
        let mut s = LineSplitter::new();
        assert_eq!(split(&mut s, b"{\"a\""), vec![]);
        assert_eq!(
            split(&mut s, b":1}\n{\"b\":2}\n{\"c"),
            vec![Ok(b"{\"a\":1}".to_vec()), Ok(b"{\"b\":2}".to_vec())]
        );
        assert_eq!(split(&mut s, b"\":3}\n"), vec![Ok(b"{\"c\":3}".to_vec())]);
    }

    #[test]
    fn a_line_at_the_cap_passes_and_one_byte_over_is_dropped() {
        let mut s = LineSplitter::new();
        let mut at_cap = vec![b'x'; MAX_LINE_BYTES];
        at_cap.push(b'\n');
        assert_eq!(split(&mut s, &at_cap), vec![Ok(vec![b'x'; MAX_LINE_BYTES])]);
        let mut over = vec![b'x'; MAX_LINE_BYTES + 1];
        over.extend_from_slice(b"\nnext\n");
        assert_eq!(
            split(&mut s, &over),
            vec![Err(MAX_LINE_BYTES + 1), Ok(b"next".to_vec())]
        );
    }

    #[test]
    fn an_over_cap_line_cut_across_chunks_is_dropped_to_its_newline() {
        let mut s = LineSplitter::new();
        assert_eq!(split(&mut s, &vec![b'x'; MAX_LINE_BYTES]), vec![]);
        assert_eq!(split(&mut s, b"yy"), vec![Err(MAX_LINE_BYTES + 2)]);
        assert_eq!(
            split(&mut s, b"still the same line"),
            vec![],
            "the rest of the line is not a new line"
        );
        assert_eq!(
            split(&mut s, b" end\n{\"ok\":1}\n"),
            vec![Ok(b"{\"ok\":1}".to_vec())]
        );
        let mut joined_over = LineSplitter::new();
        assert_eq!(
            split(&mut joined_over, &vec![b'x'; MAX_LINE_BYTES - 1]),
            vec![]
        );
        assert_eq!(
            split(&mut joined_over, b"zz\nok\n"),
            vec![Err(MAX_LINE_BYTES + 1), Ok(b"ok".to_vec())]
        );
    }
}
