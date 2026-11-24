use md5::{Digest, Md5};
use reqwest::Method;
use reqwest::header;
use serde_json::{Value, json};

use super::{OopzApi, header_val, image_dimensions, value_string};
use crate::error::{AppError, AppResult};
use crate::platform::types::Asset;

impl OopzApi {
    pub(crate) async fn signed_upload_url(&self, upload_type: &str, ext: &str) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "type": upload_type,
            "ext": ext
        }))?;
        self.send_json(Method::PUT, "/rtc/v1/cos/v1/signedUploadUrl", Some(&body))
            .await
    }

    pub(crate) async fn upload_cos_image(
        &self,
        file_name: String,
        bytes: Vec<u8>,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> AppResult<Asset> {
        if bytes.is_empty() {
            return Err(AppError::Other("不能上传空文件".into()));
        }
        let (width, height) = image_dimensions(&bytes)
            .ok_or_else(|| AppError::Other("OOPZ 仅支持上传图片".into()))?;
        let ext = image_ext(&file_name, &bytes)
            .ok_or_else(|| AppError::Other("OOPZ 仅支持上传图片".into()))?;
        let mime = match ext.as_str() {
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            _ => "image/jpeg",
        };
        let signed = self.signed_upload_url("IMAGE", &format!(".{ext}")).await?;
        let signed_url = value_string(signed.get("signedUrl"));
        let url = value_string(signed.get("url"));
        let file_key = value_string(signed.get("file"));
        if signed_url.is_empty() || !url.starts_with("https://") || file_key.is_empty() {
            return Err(AppError::Format("上传凭证缺少地址信息".into()));
        }
        let auth = value_string(signed.get("auth"));
        let total = u64::try_from(bytes.len()).unwrap_or(0);
        let hash = hex_md5(&bytes);
        let mut req = self
            .http
            .put(&signed_url)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, total);
        if !auth.is_empty() {
            req = req.header(header::AUTHORIZATION, header_val(&auth, "上传授权")?);
        }
        let resp = req.body(bytes).send().await?;
        if !resp.status().is_success() {
            return Err(AppError::Other(format!(
                "上传图片失败：HTTP {}",
                resp.status().as_u16()
            )));
        }
        progress(total, total);
        Ok(Asset {
            url,
            width: Some(width),
            height: Some(height),
            file_key: Some(file_key),
            file_size: Some(total),
            hash: Some(hash),
            display_name: Some(file_name),
            animated: Some(ext == "gif"),
            attachment_type: Some("IMAGE".into()),
        })
    }
}

fn hex_md5(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .fold(String::with_capacity(32), |mut acc, b| {
            use std::fmt::Write;
            let _ = write!(acc, "{b:02x}");
            acc
        })
}

fn image_ext(file_name: &str, bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png".into());
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("jpg".into());
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif".into());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp".into());
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        return Some("bmp".into());
    }
    let ext = file_name.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(ext),
        _ => None,
    }
}
