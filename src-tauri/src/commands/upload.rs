use std::sync::Mutex;

use tauri::{AppHandle, Emitter, State};

use super::{AppState, lock, resolve_platform};
use crate::error::{AppError, AppResult};
use crate::kook::api::check_upload;
use crate::platform::{Asset, Platform};

#[tauri::command]
pub async fn upload(
    request: tauri::ipc::Request<'_>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Asset> {
    let header = |k: &str| {
        request
            .headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let explicit = match header("x-platform").as_deref() {
        Some("oopz") => Some(Platform::Oopz),
        Some("kook") => Some(Platform::Kook),
        _ => None,
    };
    let platform = resolve_platform(&state, explicit)?;
    let id = header("x-upload-id").ok_or_else(|| AppError::Other("缺少上传 ID".into()))?;
    let name = header("x-file-name")
        .and_then(|n| {
            url::form_urlencoded::parse(format!("n={n}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "file".into());
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(AppError::Other("上传内容格式错误".into()));
    };
    let bytes = bytes.clone();
    check_upload(u64::try_from(bytes.len()).unwrap_or(u64::MAX))?;
    let cancel = std::sync::Arc::new(tokio::sync::Notify::new());
    lock(&state)?.uploads.insert(id.clone(), cancel.clone());
    let pid = id.clone();
    let progress = Box::new(move |sent: u64, total: u64| {
        let _ = app.emit(
            "upload://progress",
            serde_json::json!({ "id": pid, "sent": sent, "total": total }),
        );
    });
    let r = tokio::select! {
        r = platform.backend().upload(&state, name, bytes, progress) => r,
        () = cancel.notified() => Err(AppError::Cancelled),
    };
    if let Ok(mut s) = state.lock() {
        s.uploads.remove(&id);
    }
    r
}

#[tauri::command]
pub async fn upload_cancel(id: String, state: State<'_, Mutex<AppState>>) -> AppResult<()> {
    if let Some(n) = lock(&state)?.uploads.remove(&id) {
        n.notify_one();
    }
    Ok(())
}
