use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::crypto;
use crate::error::{AppError, AppResult};

pub(crate) const DEFAULT_HOST: &str = "gateway.oopz.cn";
const ALLOWED_HOSTS: &[&str] = &["gateway.oopz.cn", "gateway-n.oopz.cn"];
const APP_VERSION_NUMBER: &str = "91507";
const CLIENT_VERSION: &str = "0.91.507";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzProfile {
    pub uid: String,
    pub pid: String,
    pub name: String,
    pub avatar: String,
}

#[derive(Clone)]
pub(crate) struct OopzLoginResult {
    pub(crate) uid: String,
    pub(crate) signature: String,
    pub(crate) signature_near_expired: String,
}

#[must_use]
pub(crate) fn allowed_host(host: &str) -> Option<&'static str> {
    ALLOWED_HOSTS.iter().copied().find(|&h| h == host)
}

#[derive(Clone)]
pub(crate) struct OopzApi {
    http: reqwest::Client,
    base_url: String,
    device_id: String,
    auth: Option<(String, String)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginBody<'a> {
    auto: bool,
    code: &'a str,
    login_type: &'a str,
    phone: &'a str,
    #[serde(rename = "country_code")]
    country_code: &'a str,
    auto_register: bool,
    yunhai_token: &'a str,
    device_id: &'a str,
    device_ram: &'static str,
    device_processor: &'static str,
    logged_in: &'a str,
    os_edition: &'static str,
    os_version: &'static str,
    resolution: &'static str,
    graphics: &'static str,
    client_version: &'static str,
}

impl OopzApi {
    pub(crate) fn new_anon(host: Option<&str>, device_id: String) -> AppResult<Self> {
        let host = host.unwrap_or(DEFAULT_HOST);
        let safe_host =
            allowed_host(host).ok_or_else(|| AppError::Other("不支持的服务地址".into()))?;
        Self::build(format!("https://{safe_host}"), device_id, None)
    }

    pub(crate) fn with_auth(
        host: &str,
        uid: String,
        signature: String,
        device_id: String,
    ) -> AppResult<Self> {
        let safe_host =
            allowed_host(host).ok_or_else(|| AppError::Other("不支持的服务地址".into()))?;
        if uid.is_empty() || signature.is_empty() || device_id.is_empty() {
            return Err(AppError::NotLoggedIn);
        }
        Self::build(
            format!("https://{safe_host}"),
            device_id,
            Some((uid, signature)),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_base_url_for_test(
        base_url: String,
        device_id: String,
        auth: Option<(String, String)>,
    ) -> AppResult<Self> {
        Self::build(base_url, device_id, auth)
    }

    fn build(
        base_url: String,
        device_id: String,
        auth: Option<(String, String)>,
    ) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base_url,
            device_id,
            auth,
        })
    }

    pub(crate) async fn send_sms_code(
        &self,
        phone: &str,
        country_code: &str,
        ticket: &str,
        rand_str: &str,
    ) -> AppResult<()> {
        let body = serde_json::to_string(&serde_json::json!({
            "phone": phone,
            "country_code": country_code,
            "randStr": rand_str,
            "ticket": ticket,
        }))?;
        self.send_json(Method::POST, "/client/v1/sms/v2/sendSmsCode", Some(&body))
            .await?;
        Ok(())
    }

    pub(crate) async fn login_sms(
        &self,
        phone: &str,
        country_code: &str,
        code: &str,
    ) -> AppResult<OopzLoginResult> {
        let body = self.login_payload(code, "SMSCODE", phone, country_code)?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v2/login", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn login_password(
        &self,
        phone: &str,
        country_code: &str,
        password: &str,
    ) -> AppResult<OopzLoginResult> {
        let encrypted = crypto::encrypt_password(password)?;
        let body = self.login_payload(&encrypted, "PASSWORD", phone, country_code)?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v2/login", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn auto_login(&self) -> AppResult<OopzLoginResult> {
        let (_, signature) = self.auth.as_ref().ok_or(AppError::NotLoggedIn)?;
        let body = self.login_payload(signature, "SIGNATURE", "", "+86")?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v1/autoLogin", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn self_detail(&self, uid: &str) -> AppResult<OopzProfile> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("uid", uid)
            .finish();
        let target = format!("/client/v1/person/v2/selfDetail?{query}");
        let data = self.send_json(Method::GET, &target, None).await?;
        let Some(obj) = data.as_object() else {
            return Err(AppError::Format("用户信息格式错误".into()));
        };
        let resolved_uid = obj
            .get("uid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(uid)
            .to_owned();
        if resolved_uid.is_empty() {
            return Err(AppError::Format("用户信息缺少标识".into()));
        }
        Ok(OopzProfile {
            uid: resolved_uid,
            pid: value_string(obj.get("pid")),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            avatar: obj
                .get("avatar")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub(crate) async fn login_check(&self) -> AppResult<()> {
        let data = self
            .send_json(Method::GET, "/login/v1/loginCheck", None)
            .await?;
        let result = data.get("checkResult").and_then(Value::as_i64);
        if result == Some(1) {
            Ok(())
        } else {
            Err(AppError::Unauthorized("会话已过期".into()))
        }
    }

    pub(crate) async fn exit(&self) -> AppResult<()> {
        self.send_json(Method::DELETE, "/client/v1/login/v1/exit", None)
            .await?;
        Ok(())
    }

    fn login_payload(
        &self,
        code: &str,
        login_type: &str,
        phone: &str,
        country_code: &str,
    ) -> AppResult<String> {
        Ok(serde_json::to_string(&LoginBody {
            auto: true,
            code,
            login_type,
            phone,
            country_code,
            auto_register: false,
            yunhai_token: "",
            device_id: &self.device_id,
            device_ram: "TBD",
            device_processor: "0",
            logged_in: &self.device_id,
            os_edition: "web",
            os_version: "web/_BrowserName.chrome",
            resolution: "TBD",
            graphics: "TBD",
            client_version: CLIENT_VERSION,
        })?)
    }

    async fn send_json(
        &self,
        method: Method,
        target: &str,
        body: Option<&str>,
    ) -> AppResult<Value> {
        let ts = now_millis();
        let body_text = body.unwrap_or("");
        let headers = self.build_headers(target, body_text, ts)?;
        let url = format!("{}{target}", self.base_url);
        let mut req = self.http.request(method, url).headers(headers);
        if let Some(b) = body {
            req = req.body(b.to_owned());
        }
        let resp = req.send().await?;
        Self::finish(resp).await
    }

    fn build_headers(&self, target: &str, body: &str, timestamp_ms: i64) -> AppResult<HeaderMap> {
        let sign = crypto::sign_request(target, body, timestamp_ms)?;
        let mut map = HeaderMap::new();
        map.insert(
            "Oopz-Request-Id",
            header_val(&crypto::new_uuid_v4(), "请求标识")?,
        );
        map.insert(
            "Oopz-Time",
            header_val(&timestamp_ms.to_string(), "时间戳")?,
        );
        map.insert(
            "Oopz-App-Version-Number",
            HeaderValue::from_static(APP_VERSION_NUMBER),
        );
        map.insert("Oopz-Device-Id", header_val(&self.device_id, "设备标识")?);
        map.insert("Oopz-Web", HeaderValue::from_static("true"));
        map.insert("Oopz-Platform", HeaderValue::from_static("windows"));
        map.insert("Oopz-Channel", HeaderValue::from_static("Web"));
        map.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        map.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json;charset=utf-8"),
        );
        if let Some((uid, signature)) = &self.auth {
            map.insert("Oopz-Person", header_val(uid, "用户标识")?);
            map.insert("Oopz-Signature", header_val(signature, "登录凭据")?);
        }
        map.insert("Oopz-Sign", header_val(&sign, "请求签名")?);
        Ok(map)
    }

    async fn finish(resp: reqwest::Response) -> AppResult<Value> {
        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            let body = resp.bytes().await.unwrap_or_default();
            let message = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| extract_message(&v))
                .unwrap_or_else(|| "凭据无效".into());
            return Err(AppError::Unauthorized(message));
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::RateLimited);
        }
        let err = resp.error_for_status_ref().err();
        let bytes = resp.bytes().await?;
        if let Some(http_err) = err {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes)
                && let Err(app_err) = unwrap_response(&v)
            {
                return Err(app_err);
            }
            return Err(AppError::Http(http_err));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        let v: Value = serde_json::from_slice(&bytes)?;
        unwrap_response(&v)
    }
}

fn header_val(raw: &str, name: &str) -> AppResult<HeaderValue> {
    HeaderValue::from_str(raw).map_err(|_| AppError::Other(format!("{name}格式无效")))
}

fn now_millis() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

fn value_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn extract_message(v: &Value) -> Option<String> {
    for key in ["message", "error"] {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() && trimmed != "null" {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn is_unauthenticated_code(code: Option<&Value>) -> bool {
    match code {
        Some(Value::Number(n)) => n.as_i64().is_some_and(|c| matches!(c, 401 | 40100 | 40101)),
        Some(Value::String(s)) => {
            let u = s.trim().to_ascii_uppercase();
            matches!(
                u.as_str(),
                "401"
                    | "40100"
                    | "40101"
                    | "UNAUTHORIZED"
                    | "UNAUTHENTICATED"
                    | "TOKEN_EXPIRED"
                    | "INVALID_TOKEN"
            )
        }
        _ => false,
    }
}

fn parse_numeric_code(code: Option<&Value>) -> i64 {
    match code {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(400),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(400),
        _ => 400,
    }
}

fn unwrap_response(v: &Value) -> AppResult<Value> {
    let ok = v.get("status").and_then(Value::as_bool) == Some(true);
    let code_val = v.get("code");
    let code_ok = match code_val {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty() || s == "200",
        Some(Value::Number(n)) => n.as_i64() == Some(200),
        _ => false,
    };
    if ok && code_ok {
        return Ok(v.get("data").cloned().unwrap_or(Value::Null));
    }
    if is_unauthenticated_code(code_val) {
        let message = extract_message(v).unwrap_or_else(|| "凭据无效".into());
        return Err(AppError::Unauthorized(message));
    }
    let message = extract_message(v).unwrap_or_else(|| "请求失败".into());
    if v.get("data")
        .and_then(|d| d.get("type"))
        .and_then(Value::as_str)
        == Some("ERROR_RETRY_LIMIT")
    {
        return Err(AppError::RateLimited);
    }
    let code = parse_numeric_code(code_val);
    if code == 429 {
        return Err(AppError::RateLimited);
    }
    Err(AppError::Api { code, message })
}

fn parse_login_response(data: &Value) -> AppResult<OopzLoginResult> {
    if data.get("status").and_then(Value::as_str) == Some("DISABLED") {
        return Err(AppError::Unauthorized("账号已被禁用".into()));
    }
    let uid = value_string(data.get("uid"));
    let signature = value_string(data.get("signature"));
    if uid.is_empty() || signature.is_empty() {
        return Err(AppError::Format("登录响应缺少凭据".into()));
    }
    let signature_near_expired = value_string(data.get("signatureNearExpired"));
    Ok(OopzLoginResult {
        uid,
        signature,
        signature_near_expired,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn host_allowlist_accepts_only_known_oopz_gateways() {
        assert_eq!(allowed_host("gateway.oopz.cn"), Some("gateway.oopz.cn"));
        assert_eq!(allowed_host("gateway-n.oopz.cn"), Some("gateway-n.oopz.cn"));
        assert_eq!(allowed_host("evil.example"), None);
        assert!(OopzApi::new_anon(Some("evil.example"), "dev-1".into()).is_err());
        assert!(OopzApi::new_anon(Some("gateway-n.oopz.cn"), "dev-1".into()).is_ok());
    }

    #[test]
    fn error_mapping_handles_unauthorized_and_rate_limit() {
        let u1 = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "401",
            "message": "登录已过期"
        }))
        .unwrap_err();
        assert!(matches!(u1, AppError::Unauthorized(ref m) if m == "登录已过期"));

        let u2 = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "UNAUTHORIZED",
            "error": "invalid"
        }))
        .unwrap_err();
        assert!(matches!(u2, AppError::Unauthorized(_)));

        let r = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "400",
            "data": { "type": "ERROR_RETRY_LIMIT" },
            "message": "too many"
        }))
        .unwrap_err();
        assert!(matches!(r, AppError::RateLimited));

        let biz = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "1002",
            "message": "验证码错误"
        }))
        .unwrap_err();
        assert!(
            matches!(biz, AppError::Api { code: 1002, ref message } if message == "验证码错误")
        );

        let disabled = parse_login_response(&serde_json::json!({
            "status": "DISABLED"
        }))
        .err()
        .unwrap();
        assert!(matches!(disabled, AppError::Unauthorized(ref m) if m == "账号已被禁用"));
    }

    #[tokio::test]
    async fn signed_headers_and_http_status_mapping_work() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for resp_line in [
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"checkResult":1}}"#,
                ),
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"checkResult":0}}"#,
                ),
                ("HTTP/1.1 401 Unauthorized", "{}"),
                (
                    "HTTP/1.1 429 Too Many Requests",
                    r#"{"status":false,"code":"429","message":"busy"}"#,
                ),
                (
                    "HTTP/1.1 500 Internal Server Error",
                    r#"{"status":false,"code":"500","message":"server error"}"#,
                ),
            ] {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let raw = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert!(raw.contains("oopz-request-id:"), "{raw}");
                assert!(raw.contains("oopz-time:"), "{raw}");
                assert!(raw.contains("oopz-app-version-number: 91507"), "{raw}");
                assert!(raw.contains("oopz-device-id: dev-abc"), "{raw}");
                assert!(raw.contains("oopz-web: true"), "{raw}");
                assert!(raw.contains("oopz-platform: windows"), "{raw}");
                assert!(raw.contains("oopz-channel: web"), "{raw}");
                assert!(raw.contains("oopz-person: uid-1"), "{raw}");
                assert!(raw.contains("oopz-signature: sig-1"), "{raw}");
                assert!(raw.contains("oopz-sign:"), "{raw}");
                let body = resp_line.1;
                let resp = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_line.0,
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some(("uid-1".into(), "sig-1".into())),
        )
        .unwrap();
        api.login_check().await.unwrap();
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Unauthorized(ref m)) if m == "会话已过期"
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Unauthorized(ref m)) if m == "凭据无效"
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::RateLimited)
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Api { code: 500, ref message }) if message == "server error"
        ));
    }
}
