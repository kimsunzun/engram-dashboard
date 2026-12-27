//! Android's part of the link: the app context iroh's name lookup needs, the default network's changes, and the multicast lock — the last two through the app's own plugin class (`PhoneLinkPlugin.kt`).
//! No unit tests: the Android build and a run on a device are its check.
// ADR-0266 · ADR-0292

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::de::DeserializeOwned;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::{PluginApi, PluginHandle};
use tauri::tao::platform::android::prelude::{jni, main_android_context, JObject};
use tauri::{AppHandle, Emitter, Manager, Window, Wry};
use tokio::sync::{mpsc, oneshot};

use super::endpoint::MulticastLock;
use super::{Network, PhoneLink, PhoneLinkEvents, PhoneLinkState};

/// The plugin class and its package (`gen/android`; the package is the project's namespace, which the debug suffix does not change).
const PLUGIN_PACKAGE: &str = "com.engram.dashboard";
const PLUGIN_CLASS: &str = "PhoneLinkPlugin";

/// What the plugin sends on each change of the default network.
#[derive(serde::Deserialize)]
struct NetworkWord {
    online: bool,
    which: String,
}

struct TauriEvents(AppHandle);

impl PhoneLinkEvents for TauriEvents {
    fn changed(&self, state: &PhoneLinkState) {
        let _ = self.0.emit("phone-link-changed", state);
    }
}

/// Hands each call on to one task, so they reach Android in order. A call Android refused is answered as well: the search then goes on without the lock.
struct WifiMulticast(mpsc::UnboundedSender<(bool, oneshot::Sender<()>)>);

impl MulticastLock for WifiMulticast {
    fn hold(&self, on: bool) -> BoxFuture<'static, ()> {
        let (done, answer) = oneshot::channel();
        let _ = self.0.send((on, done));
        Box::pin(async move {
            let _ = answer.await;
        })
    }
}

impl WifiMulticast {
    fn on(plugin: PluginHandle<Wry>) -> Self {
        let (calls, mut asked) = mpsc::unbounded_channel::<(bool, oneshot::Sender<()>)>();
        tauri::async_runtime::spawn(async move {
            while let Some((on, done)) = asked.recv().await {
                let held = plugin
                    .run_mobile_plugin_async::<()>("holdMulticast", serde_json::json!({ "on": on }))
                    .await;
                if let Err(e) = held {
                    tracing::warn!(module = "phone_link", on, "holdMulticast failed: {e}");
                }
                let _ = done.send(());
            }
        });
        Self(calls)
    }
}

/// Opens the phone's link on the files in `dir` and manages it. Call it in the setup of the plugin `api` belongs to, before any window.
pub(in super::super) fn start<C: DeserializeOwned>(
    app: &AppHandle,
    api: &PluginApi<Wry, C>,
    dir: &Path,
) -> Result<Arc<PhoneLink>, Box<dyn std::error::Error>> {
    // Before the first endpoint: without it the lookup of the system's name servers panics inside iroh, and a panic ends this app.
    install_context()?;
    let plugin = api.register_android_plugin(PLUGIN_PACKAGE, PLUGIN_CLASS)?;
    let link = PhoneLink::open(
        dir,
        Arc::new(WifiMulticast::on(plugin.clone())),
        Arc::new(TauriEvents(app.clone())),
        false,
    );
    app.manage(link.clone());
    watch_network(plugin, link.clone());
    Ok(link)
}

fn watch_network(plugin: PluginHandle<Wry>, link: Arc<PhoneLink>) {
    let channel = Channel::<serde_json::Value>::new(move |body| {
        match read_word(&body) {
            Ok(NetworkWord { online, which }) => link.network(Network { online, which }),
            Err(e) => tracing::warn!(module = "phone_link", "a network word does not read: {e}"),
        }
        Ok(())
    });
    tauri::async_runtime::spawn(async move {
        let watching = plugin
            .run_mobile_plugin_async::<()>(
                "watchNetwork",
                serde_json::json!({ "channel": channel }),
            )
            .await;
        if let Err(e) = watching {
            tracing::warn!(
                module = "phone_link",
                "watchNetwork failed; a network change is noticed by the link's own timeouts only: {e}"
            );
        }
    });
}

fn read_word(body: &InvokeResponseBody) -> Result<NetworkWord, serde_json::Error> {
    match body {
        InvokeResponseBody::Json(text) => serde_json::from_str(text),
        InvokeResponseBody::Raw(bytes) => serde_json::from_slice(bytes),
    }
}

/// Hands the app's JVM and application context to the link adapter. The activity's own context would not do: it goes with the activity.
fn install_context() -> Result<(), Box<dyn std::error::Error>> {
    let context = main_android_context().ok_or("no activity to take the app context from")?;
    // SAFETY: tao keeps the process's `JavaVM` and a global reference to the live activity in `context`; the `JObject` only borrows that reference and deletes nothing.
    let (vm, activity) = unsafe {
        (
            jni::JavaVM::from_raw(context.java_vm.cast())?,
            JObject::from_raw(context.context_jobject.cast()),
        )
    };
    let mut env = vm.attach_current_thread()?;
    let app = env
        .call_method(
            &activity,
            "getApplicationContext",
            "()Landroid/content/Context;",
            &[],
        )?
        .l()?;
    let app = env.new_global_ref(app)?;
    // SAFETY: the VM is the process's own, and the global reference is never given back (`forget`), so both stay valid until the process ends. Nothing else in the app sets `ndk-context`.
    unsafe {
        engram_dashboard_transport::iroh::install_android_jni_context(
            vm.get_java_vm_pointer().cast(),
            app.as_obj().as_raw().cast(),
        );
    }
    std::mem::forget(app);
    Ok(())
}

/// The window came to the front or left it.
pub(in super::super) fn front(window: &Window, in_front: bool) {
    if let Some(link) = window.try_state::<Arc<PhoneLink>>() {
        link.front(in_front);
    }
}
