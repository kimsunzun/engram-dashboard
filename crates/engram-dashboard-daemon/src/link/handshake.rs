//! The daemon side of the handshake as a transport [`Handshake`] — one per accepted link: [`DaemonHandshake`] for this PC's app, [`PhoneHandshake`] for a phone (ADR-0552).
//!
//! The daemon waits for the client's first frame and decides it with [`AuthCheck`]: pass = the link goes live, refusal =
//! the `Error` text frame the upper layer encodes (`ConnectionHandlerFactory::handshake_error_frame`) then a close. The
//! auth deadline is the transport's (`Policy::connect_timeout`, measured from the end of the upgrade). `Hello` is not sent
//! here — after a `Send` the transport always awaits a reply, so the upper layer puts `Hello` in from `on_connect`.
//!
//! A client the accept-time account check refused gets [`RefusedHandshake`] instead: the same `Error` frame and a terminal close, before
//! its first frame is read — its token is never looked at (ADR-0395). A phone cut before its link got to the door gets [`CutPhoneHandshake`].
// ADR-0310, ADR-0552

use std::sync::Arc;

use engram_dashboard_transport::{Frame, Handshake, HandshakeStep};

use super::auth::{refuse_binary, AuthCheck, Refusal, VersionCheck};
use super::client::refusal;
use crate::conn_port::ConnectionHandlerFactory;
use crate::phone::admission::PhoneCut;

pub(crate) struct DaemonHandshake {
    auth: Arc<AuthCheck>,
    handlers: Arc<dyn ConnectionHandlerFactory>,
    /// The remote address, for the log lines only.
    peer: String,
}

impl DaemonHandshake {
    pub(crate) fn new(
        auth: Arc<AuthCheck>,
        handlers: Arc<dyn ConnectionHandlerFactory>,
        peer: String,
    ) -> Self {
        Self {
            auth,
            handlers,
            peer,
        }
    }

    fn reject(&self, refusal: Refusal) -> HandshakeStep {
        reject(self.handlers.as_ref(), refusal)
    }
}

fn reject(handlers: &dyn ConnectionHandlerFactory, refusal: Refusal) -> HandshakeStep {
    HandshakeStep::Reject {
        kind: refusal.kind,
        last: error_frame(handlers, &refusal.message),
        reason: refusal.message,
    }
}

/// `None` = the upper layer could not encode the text — close with no body.
fn error_frame(handlers: &dyn ConnectionHandlerFactory, message: &str) -> Option<Frame> {
    handlers.handshake_error_frame(message).map(Frame::Text)
}

/// The handshake of a phone's link: the same first frame, of which only the version is checked — the transport proved the phone's key before the
///   link was accepted. Only the phones' door makes it ([`super::server::Server::serve_phone`]).
// ADR-0552
pub(crate) struct PhoneHandshake {
    version: VersionCheck,
    handlers: Arc<dyn ConnectionHandlerFactory>,
    /// Names the phone in the log lines.
    phone: String,
}

impl PhoneHandshake {
    pub(crate) fn new(
        version: VersionCheck,
        handlers: Arc<dyn ConnectionHandlerFactory>,
        phone: String,
    ) -> Self {
        Self {
            version,
            handlers,
            phone,
        }
    }
}

impl Handshake for PhoneHandshake {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Await
    }

    fn on_frame(&self, frame: &Frame) -> HandshakeStep {
        let refused = match frame {
            Frame::Text(text) => match self.version.check_text(&self.phone, text) {
                Ok(()) => return HandshakeStep::Done,
                Err(refused) => refused,
            },
            Frame::Binary(_) => refuse_binary(&self.phone),
            // The transport answers keepalives itself and never hands one here.
            Frame::Keepalive => return HandshakeStep::Await,
        };
        HandshakeStep::Refuse {
            why: refusal::of_first_frame(&refused),
            last: error_frame(self.handlers.as_ref(), &refused.message),
        }
    }
}

/// The handshake of a phone's link whose admission was cut before the door attached it — closes with the reason, whatever the phone says.
// ADR-0552, ADR-0554
pub(crate) struct CutPhoneHandshake(pub(crate) PhoneCut);

impl Handshake for CutPhoneHandshake {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Refuse {
            why: refusal::of(self.0),
            last: None,
        }
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        self.start()
    }
}

/// The handshake of a link refused before auth — sends the refusal and closes, terminal (redialing gives the same answer).
pub(crate) struct RefusedHandshake {
    last: Option<Frame>,
    reason: &'static str,
}

impl RefusedHandshake {
    pub(crate) fn new(handlers: &dyn ConnectionHandlerFactory, reason: &'static str) -> Self {
        Self {
            last: handlers.handshake_error_frame(reason).map(Frame::Text),
            reason,
        }
    }
}

impl Handshake for RefusedHandshake {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Reject {
            kind: engram_dashboard_transport::RejectKind::Terminal,
            last: self.last.clone(),
            reason: self.reason.to_owned(),
        }
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        self.start()
    }
}

impl Handshake for DaemonHandshake {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Await
    }

    fn on_frame(&self, frame: &Frame) -> HandshakeStep {
        match frame {
            Frame::Text(text) => match self.auth.check_text(&self.peer, text) {
                Ok(()) => HandshakeStep::Done,
                Err(refusal) => self.reject(refusal),
            },
            Frame::Binary(_) => self.reject(refuse_binary(&self.peer)),
            // The transport answers keepalives itself and never hands one here.
            Frame::Keepalive => HandshakeStep::Await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use engram_dashboard_protocol::handshake::AuthFrame;
    use engram_dashboard_protocol::Secret;
    use engram_dashboard_transport::{LinkRefusal, RejectKind};

    use crate::conn_port::{ConnId, ConnOrigin, ConnectionHandler};

    struct EchoFactory;

    impl ConnectionHandlerFactory for EchoFactory {
        fn handler_for(&self, _: ConnId, _: ConnOrigin) -> Arc<dyn ConnectionHandler> {
            unreachable!("the handshake never makes a handler")
        }
        fn handshake_error_frame(&self, message: &str) -> Option<String> {
            Some(format!("error:{message}"))
        }
    }

    fn handshake() -> DaemonHandshake {
        DaemonHandshake::new(
            Arc::new(AuthCheck::new("tok".into(), 7)),
            Arc::new(EchoFactory),
            "peer".into(),
        )
    }

    fn auth(token: &str) -> Frame {
        Frame::Text(
            serde_json::to_string(&AuthFrame::Auth {
                token: Secret::new(token),
                protocol_version: 7,
            })
            .unwrap(),
        )
    }

    #[test]
    fn the_daemon_waits_for_the_client_first() {
        assert!(matches!(handshake().start(), HandshakeStep::Await));
    }

    #[test]
    fn a_refused_link_gets_the_error_frame_and_a_terminal_close_before_any_frame() {
        let refused = RefusedHandshake::new(&EchoFactory, "not yours");
        match refused.start() {
            HandshakeStep::Reject { kind, last, reason } => {
                assert_eq!(kind, RejectKind::Terminal);
                assert_eq!(last, Some(Frame::Text("error:not yours".into())));
                assert_eq!(reason, "not yours");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_good_auth_frame_ends_the_handshake() {
        assert!(matches!(
            handshake().on_frame(&auth("tok")),
            HandshakeStep::Done
        ));
    }

    /// ADR-0554: a phone is told a version mismatch with the daemon's number; a first frame that is none has no reason of its own.
    #[test]
    fn a_phones_first_frame_is_refused_with_a_typed_reason_after_the_error_frame() {
        let phone = PhoneHandshake::new(
            AuthCheck::new("tok".into(), 8).version_check(),
            Arc::new(EchoFactory),
            "phone".into(),
        );
        for (frame, expected, text) in [
            (
                auth(""),
                LinkRefusal::Version { number: Some(8) },
                "error:protocol_version mismatch: client 7 != server 8",
            ),
            (
                Frame::Binary(vec![1]),
                LinkRefusal::NotAccepted,
                "error:expected Auth text frame",
            ),
            (
                Frame::Text("{".into()),
                LinkRefusal::NotAccepted,
                "error:invalid first frame",
            ),
        ] {
            match phone.on_frame(&frame) {
                HandshakeStep::Refuse { why, last } => {
                    assert_eq!(why, expected);
                    assert_eq!(last, Some(Frame::Text(text.into())));
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_refusal_sends_the_upper_layer_error_frame_then_closes() {
        match handshake().on_frame(&auth("other")) {
            HandshakeStep::Reject { kind, last, reason } => {
                assert_eq!(kind, RejectKind::Retryable);
                assert_eq!(last, Some(Frame::Text("error:auth failed".into())));
                assert_eq!(reason, "auth failed");
            }
            other => panic!("{other:?}"),
        }
        match handshake().on_frame(&Frame::Binary(vec![1])) {
            HandshakeStep::Reject { kind, last, .. } => {
                assert_eq!(kind, RejectKind::Terminal);
                assert_eq!(
                    last,
                    Some(Frame::Text("error:expected Auth text frame".into()))
                );
            }
            other => panic!("{other:?}"),
        }
    }
}
