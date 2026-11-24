use reqwest::Method;
use serde::Serialize;
use serde_json::Value;

use super::{CLIENT_VERSION, OopzApi, OopzLoginResult, OopzProfile, value_string};
use crate::error::{AppError, AppResult};
use crate::oopz::crypto;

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
        let pid = {
            let p = value_string(obj.get("pid"));
            if p.is_empty() {
                value_string(obj.get("userCommonId"))
            } else {
                p
            }
        };
        Ok(OopzProfile {
            uid: resolved_uid,
            pid,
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
}

pub(super) fn parse_login_response(data: &Value) -> AppResult<OopzLoginResult> {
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
