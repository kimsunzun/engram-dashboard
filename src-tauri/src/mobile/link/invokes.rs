//! The page's calls about the phone's link. They need no PC and no connection; each answers with the state after it, and a refused one with the text for the row the person used.
//! A person's retry is `daemon_start` (`mobile::answers::ask_the_pc`), how the connection stands the shared `daemon_connection_state`.
// ADR-0551

use std::sync::Arc;

use tauri::State;

use super::{PhoneLink, PhoneLinkMethods, PhoneLinkState};

type Link<'a> = State<'a, Arc<PhoneLink>>;

/// Off the main thread: a change writes a file.
async fn change(
    link: &Link<'_>,
    make: impl FnOnce(&Arc<PhoneLink>) -> Result<(), String> + Send + 'static,
) -> Result<PhoneLinkState, String> {
    let link = link.inner().clone();
    tauri::async_runtime::spawn_blocking(move || make(&link).map(|()| link.state()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn phone_link_state(link: Link<'_>) -> PhoneLinkState {
    link.state()
}

/// Adds the PC, or changes its name or address. `address` = `ip:port`.
#[tauri::command]
pub(crate) async fn phone_link_set_pc(
    link: Link<'_>,
    id: String,
    name: String,
    address: Option<String>,
) -> Result<PhoneLinkState, String> {
    change(&link, move |link| {
        link.set_pc(&id, &name, address.as_deref())
    })
    .await
}

#[tauri::command]
pub(crate) async fn phone_link_remove_pc(link: Link<'_>) -> Result<PhoneLinkState, String> {
    change(&link, PhoneLink::remove_pc).await
}

/// "Ask again" after the PC removed this phone.
#[tauri::command]
pub(crate) async fn phone_link_ask_again(link: Link<'_>) -> Result<PhoneLinkState, String> {
    change(&link, PhoneLink::ask_again).await
}

#[tauri::command]
pub(crate) async fn phone_link_set_methods(
    link: Link<'_>,
    methods: PhoneLinkMethods,
) -> Result<PhoneLinkState, String> {
    change(&link, move |link| link.set_methods(methods)).await
}

/// A new key, so a new ID; the PC has to add the phone again.
#[tauri::command]
pub(crate) async fn phone_link_new_id(link: Link<'_>) -> Result<PhoneLinkState, String> {
    change(&link, PhoneLink::new_id).await
}
