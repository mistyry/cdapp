use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{DEFAULT_HOST, OopzApi, OopzProfile, allowed_host};
use crate::error::{AppError, AppResult};

const REFRESH_WINDOW_SECS: u64 = 3 * 24 * 60 * 60;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OopzCredential {
    pub uid: String,
    pub signature: String,
    pub device_id: String,
    pub signature_near_expired: String,
    pub api_host: String,
}

impl Default for OopzCredential {
    fn default() -> Self {
        Self {
            uid: String::new(),
            signature: String::new(),
            device_id: String::new(),
            signature_near_expired: String::new(),
            api_host: DEFAULT_HOST.to_owned(),
        }
    }
}

impl fmt::Debug for OopzCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OopzCredential")
            .field("uid", &self.uid)
            .field(
                "signature",
                if self.signature.is_empty() {
                    &""
                } else {
                    &"[REDACTED]"
                },
            )
            .field("device_id", &self.device_id)
            .field("signature_near_expired", &self.signature_near_expired)
            .field("api_host", &self.api_host)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct OopzSession {
    pub cred: OopzCredential,
}

fn path() -> AppResult<PathBuf> {
    #[cfg(test)]
    if let Some(p) = tests::PATH.get() {
        return Ok(p.clone());
    }
    crate::storage::credentials_file(crate::platform::Platform::Oopz)
        .ok_or_else(|| AppError::Other("凭据存储未初始化".into()))
}

pub(crate) fn load() -> AppResult<Option<OopzCredential>> {
    match fs::read(path()?) {
        Ok(b) => Ok(serde_json::from_slice::<OopzCredential>(&b)
            .ok()
            .filter(|c| !c.uid.is_empty() && !c.signature.is_empty() && !c.device_id.is_empty())
            .map(|mut c| {
                if allowed_host(&c.api_host).is_none() {
                    DEFAULT_HOST.clone_into(&mut c.api_host);
                }
                c
            })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn save(cred: &OopzCredential) -> AppResult<()> {
    let bytes = crate::storage::json_bytes(cred)?;
    crate::storage::write_raw(&path()?, &bytes, true)?;
    Ok(())
}

pub(crate) fn clear() -> AppResult<()> {
    crate::storage::remove_raw(&path()?)?;
    Ok(())
}

pub(crate) fn jwt_exp(token: &str) -> Option<u64> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let _sig = parts.next()?;
    if parts.next().is_some() || payload.is_empty() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let value: Value = serde_json::from_slice(&decoded).ok()?;
    let exp = value.get("exp")?;
    if let Some(n) = exp.as_u64() {
        return Some(n);
    }
    exp.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                n as u64
            }
        })
}

#[must_use]
pub(crate) fn should_refresh(cred: &OopzCredential, now_secs: u64) -> bool {
    if let Ok(near) = cred.signature_near_expired.trim().parse::<u64>()
        && near > 0
        && now_secs >= near
    {
        return true;
    }
    if let Some(exp) = jwt_exp(&cred.signature)
        && exp.saturating_sub(now_secs) < REFRESH_WINDOW_SECS
    {
        return true;
    }
    false
}

pub(crate) struct RestoreOutcome {
    pub(crate) refreshed: Option<OopzCredential>,
    pub(crate) result: AppResult<(OopzCredential, OopzProfile)>,
}

pub(crate) async fn restore(cred: &OopzCredential) -> RestoreOutcome {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let host = allowed_host(&cred.api_host).unwrap_or(DEFAULT_HOST);
    restore_with_host(cred, now_secs, |c| {
        OopzApi::with_auth(
            host,
            c.uid.clone(),
            c.signature.clone(),
            c.device_id.clone(),
        )
    })
    .await
}

async fn restore_with_host<F>(cred: &OopzCredential, now_secs: u64, make_api: F) -> RestoreOutcome
where
    F: Fn(&OopzCredential) -> AppResult<OopzApi>,
{
    let mut updated = cred.clone();
    let mut refreshed = None;
    if should_refresh(&updated, now_secs) {
        let api = match make_api(&updated) {
            Ok(a) => a,
            Err(e) => {
                return RestoreOutcome {
                    refreshed: None,
                    result: Err(e),
                };
            }
        };
        let fresh = match api.auto_login().await {
            Ok(f) => f,
            Err(e) => {
                return RestoreOutcome {
                    refreshed: None,
                    result: Err(e),
                };
            }
        };
        updated.uid = fresh.uid;
        updated.signature = fresh.signature;
        updated.signature_near_expired = fresh.signature_near_expired;
        refreshed = Some(updated.clone());
    }

    let api = match make_api(&updated) {
        Ok(a) => a,
        Err(e) => {
            return RestoreOutcome {
                refreshed,
                result: Err(e),
            };
        }
    };
    match verify_session(&api, &updated.uid).await {
        Ok(profile) => RestoreOutcome {
            refreshed,
            result: Ok((updated, profile)),
        },
        Err(AppError::Unauthorized(_)) if refreshed.is_none() => {
            let fresh = match api.auto_login().await {
                Ok(f) => f,
                Err(e) => {
                    return RestoreOutcome {
                        refreshed: None,
                        result: Err(e),
                    };
                }
            };
            updated.uid = fresh.uid;
            updated.signature = fresh.signature;
            updated.signature_near_expired = fresh.signature_near_expired;
            let refreshed = Some(updated.clone());
            let fresh_api = match make_api(&updated) {
                Ok(a) => a,
                Err(e) => {
                    return RestoreOutcome {
                        refreshed,
                        result: Err(e),
                    };
                }
            };
            match verify_session(&fresh_api, &updated.uid).await {
                Ok(profile) => RestoreOutcome {
                    refreshed,
                    result: Ok((updated, profile)),
                },
                Err(AppError::Unauthorized(m)) => RestoreOutcome {
                    refreshed: None,
                    result: Err(AppError::Unauthorized(m)),
                },
                Err(e) => RestoreOutcome {
                    refreshed,
                    result: Err(e),
                },
            }
        }
        Err(AppError::Unauthorized(m)) => RestoreOutcome {
            refreshed: None,
            result: Err(AppError::Unauthorized(m)),
        },
        Err(e) => RestoreOutcome {
            refreshed,
            result: Err(e),
        },
    }
}

async fn verify_session(api: &OopzApi, uid: &str) -> AppResult<OopzProfile> {
    let profile = api.self_detail(uid).await?;
    api.login_check().await?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const FILE: &str = "oopz.json";
    pub(super) static PATH: OnceLock<PathBuf> = OnceLock::new();

    fn make_jwt(claims: &Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).unwrap());
        format!("{header}.{payload}.sig")
    }

    #[test]
    fn save_load_overwrite_corrupt_delete_and_debug_redact() {
        let dir = std::env::temp_dir().join(format!("cdapp-oopz-cred-{}", std::process::id()));
        let _ = PATH.set(dir.join(FILE));
        assert_eq!(load().unwrap(), None);

        let c1 = OopzCredential {
            uid: "u1".into(),
            signature: "secret-sig-1".into(),
            device_id: "dev1".into(),
            signature_near_expired: "1800000000".into(),
            api_host: DEFAULT_HOST.into(),
        };
        save(&c1).unwrap();
        let dbg = format!("{c1:?}");
        assert!(!dbg.contains("secret-sig-1"));
        assert!(dbg.contains("[REDACTED]"));

        let c2 = OopzCredential {
            uid: "u1".into(),
            signature: "secret-sig-2".into(),
            device_id: "dev1".into(),
            signature_near_expired: "1900000000".into(),
            api_host: "gateway-n.oopz.cn".into(),
        };
        save(&c2).unwrap();
        assert_eq!(load().unwrap(), Some(c2));

        let saved: Value = serde_json::from_slice(&fs::read(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(saved["v"], 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        fs::write(
            dir.join(FILE),
            br#"{"uid":"u1","signature":"s","device_id":"d","api_host":"evil.example"}"#,
        )
        .unwrap();
        let loaded = load().unwrap().unwrap();
        assert_eq!(loaded.api_host, DEFAULT_HOST);

        fs::write(dir.join(FILE), b"{}").unwrap();
        assert_eq!(load().unwrap(), None);
        fs::write(dir.join(FILE), b"broken").unwrap();
        assert_eq!(load().unwrap(), None);

        clear().unwrap();
        clear().unwrap();
        assert_eq!(load().unwrap(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn should_refresh_parses_near_expired_and_jwt_exp() {
        let now = 1_700_000_000;
        let fresh_jwt = make_jwt(&serde_json::json!({ "exp": now + 10 * 86_400 }));
        let near_jwt = make_jwt(&serde_json::json!({ "exp": now + 2 * 86_400 }));

        let base = OopzCredential {
            uid: "u".into(),
            signature: fresh_jwt,
            device_id: "d".into(),
            signature_near_expired: (now + 5 * 86_400).to_string(),
            api_host: DEFAULT_HOST.into(),
        };
        assert!(!should_refresh(&base, now));

        let by_near = OopzCredential {
            signature_near_expired: now.to_string(),
            ..base.clone()
        };
        assert!(should_refresh(&by_near, now));

        let by_jwt = OopzCredential {
            signature: near_jwt,
            signature_near_expired: String::new(),
            ..base
        };
        assert!(should_refresh(&by_jwt, now));
        assert_eq!(jwt_exp("invalid.jwt"), None);
    }

    #[tokio::test]
    async fn restore_falls_back_to_auto_login_on_unauthorized() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let responses = [
                (
                    "HTTP/1.1 401 Unauthorized",
                    r#"{"status":false,"code":"401","message":"expired"}"#,
                ),
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"uid":"u1","signature":"new-sig","signatureNearExpired":"1900000000"}}"#,
                ),
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"uid":"u1","pid":"123","name":"alice","avatar":"https://a"}}"#,
                ),
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"checkResult":1}}"#,
                ),
            ];
            for (status, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await.unwrap();
                let resp = format!(
                    "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let now = 1_700_000_000;
        let cred = OopzCredential {
            uid: "u1".into(),
            signature: make_jwt(&serde_json::json!({ "exp": now + 10 * 86_400 })),
            device_id: "dev1".into(),
            signature_near_expired: (now + 10 * 86_400).to_string(),
            api_host: DEFAULT_HOST.into(),
        };
        let base_url = format!("http://{addr}");
        let outcome = restore_with_host(&cred, now, |c| {
            OopzApi::with_base_url_for_test(
                base_url.clone(),
                c.device_id.clone(),
                Some((c.uid.clone(), c.signature.clone())),
            )
        })
        .await;
        assert_eq!(
            outcome.refreshed.as_ref().map(|c| c.signature.as_str()),
            Some("new-sig")
        );
        let (updated, profile) = outcome.result.unwrap();
        assert_eq!(updated.signature, "new-sig");
        assert_eq!(profile.name, "alice");
        assert_eq!(profile.pid, "123");
    }

    async fn serve_sequence(responses: Vec<(&'static str, &'static str)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await.unwrap();
                let resp = format!(
                    "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn restore_preserves_refreshed_credential_when_verify_hits_transient_error() {
        let now = 1_700_000_000;
        let pre_refresh_base = serve_sequence(vec![
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"uid":"u1","signature":"rotated-pre","signatureNearExpired":"1900000000"}}"#,
            ),
            (
                "HTTP/1.1 500 Internal Server Error",
                r#"{"status":false,"code":"500","message":"temporary"}"#,
            ),
        ])
        .await;
        let near_cred = OopzCredential {
            uid: "u1".into(),
            signature: make_jwt(&serde_json::json!({ "exp": now + 60 })),
            device_id: "dev1".into(),
            signature_near_expired: (now - 10).to_string(),
            api_host: DEFAULT_HOST.into(),
        };
        let out_pre = restore_with_host(&near_cred, now, |c| {
            OopzApi::with_base_url_for_test(
                pre_refresh_base.clone(),
                c.device_id.clone(),
                Some((c.uid.clone(), c.signature.clone())),
            )
        })
        .await;
        assert_eq!(
            out_pre.refreshed.as_ref().map(|c| c.signature.as_str()),
            Some("rotated-pre")
        );
        assert!(matches!(
            out_pre.result,
            Err(AppError::Api { code: 500, .. })
        ));

        let fallback_base = serve_sequence(vec![
            (
                "HTTP/1.1 401 Unauthorized",
                r#"{"status":false,"code":"401","message":"expired"}"#,
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"uid":"u1","signature":"rotated-401","signatureNearExpired":"1900000000"}}"#,
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"uid":"u1","pid":"123","name":"alice","avatar":""}}"#,
            ),
            (
                "HTTP/1.1 502 Bad Gateway",
                r#"{"status":false,"code":"502","message":"upstream"}"#,
            ),
        ])
        .await;
        let fresh_cred = OopzCredential {
            uid: "u1".into(),
            signature: make_jwt(&serde_json::json!({ "exp": now + 10 * 86_400 })),
            device_id: "dev1".into(),
            signature_near_expired: (now + 10 * 86_400).to_string(),
            api_host: DEFAULT_HOST.into(),
        };
        let out_401 = restore_with_host(&fresh_cred, now, |c| {
            OopzApi::with_base_url_for_test(
                fallback_base.clone(),
                c.device_id.clone(),
                Some((c.uid.clone(), c.signature.clone())),
            )
        })
        .await;
        assert_eq!(
            out_401.refreshed.as_ref().map(|c| c.signature.as_str()),
            Some("rotated-401")
        );
        assert!(matches!(
            out_401.result,
            Err(AppError::Api { code: 502, .. })
        ));

        let unauthorized_base = serve_sequence(vec![
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"uid":"u1","signature":"rotated-bad","signatureNearExpired":"1900000000"}}"#,
            ),
            (
                "HTTP/1.1 401 Unauthorized",
                r#"{"status":false,"code":"401","message":"revoked"}"#,
            ),
        ])
        .await;
        let out_unauth = restore_with_host(&near_cred, now, |c| {
            OopzApi::with_base_url_for_test(
                unauthorized_base.clone(),
                c.device_id.clone(),
                Some((c.uid.clone(), c.signature.clone())),
            )
        })
        .await;
        assert_eq!(out_unauth.refreshed, None);
        assert!(matches!(out_unauth.result, Err(AppError::Unauthorized(_))));
    }
}
