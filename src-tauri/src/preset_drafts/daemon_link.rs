//! Which daemon the shell is connected to, and on which connection — the module head's "A save goes out on one daemon connection".

use engram_dashboard_base::sync;

use super::types::SaveOutcome;
use super::PresetDrafts;

#[derive(Default)]
pub(super) struct Connected {
    /// Raised on every link change, so a read answered for an older link is not kept.
    epoch: u64,
    /// The connected daemon's id and the connection generation it was read on.
    id: Option<(u64, String)>,
}

impl PresetDrafts {
    /// The connection the save goes out on: the known id's, or one read now — only when no link change came during that read.
    pub(super) async fn daemon_link(&self, wanted: &str) -> Result<u64, SaveOutcome> {
        let (epoch, known) = {
            let s = sync::lock(&self.state);
            (s.connected.epoch, s.connected.id.clone())
        };
        let (link, connected) = match known {
            Some(known) => known,
            None => match self.daemon.daemon_id().await {
                Ok((link, id)) => {
                    let mut s = sync::lock(&self.state);
                    if s.connected.epoch != epoch {
                        return Err(SaveOutcome::LinkChanged);
                    }
                    s.connected.id = Some((link, id.clone()));
                    (link, id)
                }
                Err(failure) => {
                    return Err(SaveOutcome::DaemonUnknown {
                        message: failure.message(),
                    })
                }
            },
        };
        if connected == wanted {
            Ok(link)
        } else {
            Err(SaveOutcome::DaemonChanged { connected })
        }
    }

    /// A request bound to `link` found another connection live: the id known for `link` is stale.
    pub(super) fn forget_link(&self, link: u64) {
        let mut s = sync::lock(&self.state);
        if s.connected
            .id
            .as_ref()
            .is_some_and(|(known, _)| *known == link)
        {
            s.connected.id = None;
        }
    }

    /// No daemon connection is open — the connected id is unknown until the next one reads it.
    pub fn link_down(&self) {
        let mut s = sync::lock(&self.state);
        s.connected.epoch += 1;
        s.connected.id = None;
    }

    /// The daemon connection of generation `link` opened: its id is read (`library.status`) and kept when it was read on that
    /// very connection; a failed read leaves it unknown and a save reads it again.
    pub async fn link_up(&self, link: u64) {
        let epoch = {
            let mut s = sync::lock(&self.state);
            s.connected.epoch += 1;
            s.connected.id = None;
            s.connected.epoch
        };
        match self.daemon.daemon_id().await {
            Ok((read_on, id)) => {
                let mut s = sync::lock(&self.state);
                if read_on == link && s.connected.epoch == epoch {
                    s.connected.id = Some((read_on, id));
                }
            }
            Err(failure) => tracing::warn!(
                "library.status unread at connect; a draft save reads it again: {}",
                failure.message()
            ),
        }
    }
}
