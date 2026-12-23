//! The helpers behind the `acp/` Debug rule (`acp/mod.rs` head): what a hand-written `Debug` prints in place of peer text.
//! The fake ACP agent bin compiles this file, `schema.rs` and `rpc.rs` by `#[path]` (`src/bin/fake_acp/acp.rs`), so these
//!   three name nothing outside `acp/` but each other.
// ADR-0476

use std::fmt;

use serde::Serialize;
use serde_json::Value;

/// The Debug of a schema type that carries peer text: `TypeName(len=N)`, N = the byte length of its JSON form.
macro_rules! opaque_debug {
    ($($name:ident),* $(,)?) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, concat!(stringify!($name), "(len={})"), crate::acp::json_len(self))
            }
        }
    )*};
}

/// The byte length of a value's JSON form; 0 when it cannot be written.
pub(crate) fn json_len<T: Serialize + ?Sized>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

/// A byte length in a Debug print, in place of the text.
pub(crate) struct Len(pub(crate) usize);

impl fmt::Debug for Len {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "len={}", self.0)
    }
}

/// A method name in a Debug print: one of ours as written, any other as its length.
pub(crate) struct MethodName<'a>(pub(crate) &'a str);

impl fmt::Debug for MethodName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if super::schema::method::ALL.contains(&self.0) {
            write!(f, "{}", self.0)
        } else {
            write!(f, "<other len={}>", self.0.len())
        }
    }
}

/// A JSON value's kind and size in a Debug print, in place of its content.
pub(crate) struct Shape<'a>(pub(crate) &'a Value);

impl fmt::Debug for Shape<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Value::Null => write!(f, "<null>"),
            Value::Bool(_) => write!(f, "<bool>"),
            Value::Number(_) => write!(f, "<number>"),
            Value::String(s) => write!(f, "<string len={}>", s.len()),
            Value::Array(items) => write!(f, "<array of {}>", items.len()),
            Value::Object(fields) => write!(f, "<object of {}>", fields.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::MARKER;

    #[test]
    fn only_our_method_names_print_as_written() {
        assert_eq!(
            format!("{:?}", MethodName("session/update")),
            "session/update"
        );
        assert_eq!(
            format!("{:?}", MethodName(MARKER)),
            format!("<other len={}>", MARKER.len())
        );
    }

    #[test]
    fn a_json_shape_prints_no_content() {
        let value = serde_json::json!({ MARKER: [MARKER, { "k": MARKER }] });
        assert_eq!(format!("{:?}", Shape(&value)), "<object of 1>");
        assert_eq!(
            format!("{:?}", Shape(&Value::from(MARKER))),
            format!("<string len={}>", MARKER.len())
        );
    }
}
