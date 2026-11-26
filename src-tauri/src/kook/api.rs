use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, RequestBuilder};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{BASE, CLIENT_VERSION, USER_AGENT};
use crate::error::{AppError, AppResult};

mod dm;
mod guild;
mod message;
#[cfg(test)]
mod tests;
mod voice;

pub use self::dm::DM_PAGE;
pub use self::message::{HISTORY_PAGE, UPLOAD_LIMIT, check_upload, msg_type};

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    token: Option<String>,
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub fn new(token: Option<String>) -> AppResult<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("zh-CN"));
        headers.insert("x-client-version", HeaderValue::from_static(CLIENT_VERSION));
        headers.insert(
            "x-client-utm",
            HeaderValue::from_static("official.site....web"),
        );
        headers.insert(
            header::REFERER,
            HeaderValue::from_static("https://www.kookapp.cn/app/"),
        );
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .timeout(std::time::Duration::from_secs(15))
            .build()?;
        Ok(Self { http, token })
    }

    #[must_use]
    pub fn with_token(&self, token: Option<String>) -> Self {
        Self {
            http: self.http.clone(),
            token,
        }
    }

    #[must_use]
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub(super) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let req = self.http.request(method, format!("{BASE}{path}"));
        match &self.token {
            Some(t) => req.header(header::AUTHORIZATION, t),
            None => req,
        }
    }

    pub(super) async fn send(req: RequestBuilder) -> AppResult<Value> {
        Self::finish(req.send().await?).await
    }

    pub(super) async fn finish(resp: reqwest::Response) -> AppResult<Value> {
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            return Err(unauthorized(&body));
        }
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::RateLimited);
        }
        if resp.status().is_client_error() {
            let err = resp.error_for_status_ref().map(|_| ()).unwrap_err();
            let bytes = resp.bytes().await.unwrap_or_default();
            return Err(client_error(&bytes).unwrap_or(AppError::Http(err)));
        }
        let bytes = resp.error_for_status()?.bytes().await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        let body: Value = serde_json::from_slice(&bytes)?;
        unwrap(body)
    }

    pub async fn get_external(&self, url: &str) -> AppResult<Value> {
        let bytes = self
            .http
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut out)
                .map_err(|e| AppError::Format(format!("解压失败：{e}")))?;
            return Ok(serde_json::from_slice(&out)?);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn get_bytes(&self, url: &str) -> AppResult<bytes::Bytes> {
        Ok(self
            .http
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?)
    }

    pub(super) async fn get_image(&self, url: &str) -> AppResult<(String, String, bytes::Bytes)> {
        let resp = self.http.get(url).send().await?.error_for_status()?;
        let final_url = resp.url().as_str().to_owned();
        let content_type = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let bytes = resp.bytes().await?;
        Ok((final_url, content_type, bytes))
    }

    pub async fn get<Q: Serialize + ?Sized>(&self, path: &str, query: &Q) -> AppResult<Value> {
        Self::send(self.request(Method::GET, path).query(query)).await
    }

    pub async fn post<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> AppResult<Value> {
        Self::send(self.request(Method::POST, path).json(body)).await
    }

    pub async fn delete(&self, path: &str) -> AppResult<Value> {
        Self::send(self.request(Method::DELETE, path)).await
    }

    pub(super) async fn delete_json<B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
    ) -> AppResult<Value> {
        Self::send(self.request(Method::DELETE, path).json(body)).await
    }

    pub(super) async fn reaction_v2(
        &self,
        path: &str,
        msg_id: &str,
        emoji: &str,
        add: bool,
    ) -> AppResult<()> {
        let body = json!({ "id": msg_id, "emoji": emoji });
        if add {
            self.post(path, &body).await.map(drop)
        } else {
            self.delete_json(path, &body).await.map(drop)
        }
    }

    pub(super) async fn get_with_session(
        &self,
        path: &str,
        query: &[(&str, &str)],
        session: &str,
    ) -> AppResult<Value> {
        Self::send(
            self.request(Method::GET, path)
                .query(query)
                .header("x-client-sessionid", session),
        )
        .await
    }

    pub async fn get_as<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        path: &str,
        query: &Q,
    ) -> AppResult<T> {
        Ok(serde_json::from_value(self.get(path, query).await?)?)
    }
}

pub(super) fn is_personal_emoji(emoji: &str) -> bool {
    emoji.split('/').count() == 3
}

pub(super) fn reaction_settled(add: bool, e: &AppError) -> bool {
    match e {
        AppError::Api {
            code: 40000,
            message,
        } => {
            if add {
                message.contains("已经点过")
            } else {
                message.contains("reaction不存在")
            }
        }
        _ => false,
    }
}

pub(super) fn nonce() -> String {
    format!("{:x}", rand::random::<u64>())
}

pub(super) fn unwrap(body: Value) -> AppResult<Value> {
    if let Value::Object(map) = &body
        && let (Some(code), true) = (
            map.get("code").and_then(Value::as_i64),
            map.contains_key("data"),
        )
    {
        if code == 401 {
            return Err(unauthorized(&body));
        }
        if code != 0 {
            let message = map
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            return Err(AppError::Api { code, message });
        }
        return Ok(map.get("data").cloned().unwrap_or(Value::Null));
    }
    Ok(body)
}

pub(super) fn client_error(bytes: &[u8]) -> Option<AppError> {
    let body: Value = serde_json::from_slice(bytes).ok()?;
    let code = body
        .get("code")
        .and_then(Value::as_i64)
        .filter(|c| *c != 0)?;
    if code == 401 {
        return Some(unauthorized(&body));
    }
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some(AppError::Api { code, message })
}

fn unauthorized(body: &Value) -> AppError {
    AppError::Unauthorized(
        body.get("message")
            .and_then(Value::as_str)
            .unwrap_or("凭据无效")
            .to_owned(),
    )
}

pub(crate) fn str_field(v: &Value, key: &str) -> AppResult<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| AppError::Other(format!("响应缺少字段 {key}")))
}
