//! The bridge's framing and message modules, compiled into the fake by `#[path]` so it speaks what the link speaks.
#![allow(dead_code)]

#[macro_use]
#[path = "../../acp/debug.rs"]
mod debug;
#[path = "../../acp/rpc.rs"]
pub(crate) mod rpc;
#[path = "../../acp/schema.rs"]
pub(crate) mod schema;

pub(crate) use debug::{json_len, Len, MethodName, Shape};
