//! `app_to_background`: what Back does on a page with nothing open — the task goes to the background and the process stays.

use tauri::WebviewWindow;

/// Sends the app to the background, as the activity's own Back does (`MainActivity.kt`). Answers once the call is handed to the activity's thread.
#[tauri::command]
pub(crate) fn app_to_background(window: WebviewWindow) -> Result<(), String> {
    window
        .with_webview(|webview| {
            webview.jni_handle().exec(|env, activity, _| {
                if let Err(e) = env.call_method(activity, "moveTaskToBack", "(Z)Z", &[true.into()])
                {
                    tracing::warn!(module = "mobile", "moveTaskToBack failed: {e}");
                }
            });
        })
        .map_err(|e| e.to_string())
}
