use super::dm::dm_delete_result;
use super::voice::golive_active;
use super::*;

#[test]
fn golive_owned_by_expire() {
    let info = |std: u64, pro: u64| json!({ "items": [{ "id": 10015, "expire": std }, { "id": 10016, "expire": pro }] });
    assert!(!golive_active(&info(0, 0), 100));
    assert!(golive_active(&info(200, 0), 100));
    assert!(golive_active(&info(0, 200), 100));
    assert!(!golive_active(&info(50, 0), 100));
    assert!(!golive_active(
        &json!({ "items": [{ "id": 1, "expire": 200 }] }),
        100
    ));
    assert!(!golive_active(&json!({}), 100));
}

#[test]
fn upload_size_checked_locally() {
    assert!(check_upload(0).is_err());
    assert!(check_upload(1).is_ok());
    assert!(check_upload(UPLOAD_LIMIT).is_ok());
    let e = check_upload(UPLOAD_LIMIT + 1).unwrap_err();
    assert_eq!(e.kind(), crate::error::ErrorKind::Local);
}

#[test]
fn client_error_body_keeps_code() {
    let e = client_error(
        br#"{"code":40310,"message":"\u9891\u9053\u5bc6\u7801\u9519\u8bef","data":[]}"#,
    )
    .unwrap();
    assert!(matches!(e, AppError::Api { code: 40310, .. }));
    assert!(matches!(
        client_error(br#"{"code":401,"message":"x"}"#),
        Some(AppError::Unauthorized(_))
    ));
    assert!(client_error(b"<html>").is_none());
    assert!(client_error(br#"{"code":0}"#).is_none());
}

#[tokio::test]
async fn http_401_status_is_unauthorized() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        for body in [r#"{"code":0,"message":"token 失效"}"#, "<html>"] {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).await.unwrap();
        }
    });
    let api = Api::new(None).unwrap();
    for _ in 0..2 {
        let resp = api
            .http
            .get(format!("http://{addr}/api/v3/gateway/index"))
            .send()
            .await
            .unwrap();
        let e = Api::finish(resp).await.unwrap_err();
        assert!(matches!(e, AppError::Unauthorized(_)), "{e:?}");
    }
}

#[test]
fn code_401_is_unauthorized() {
    let e = unwrap(json!({"code": 401, "message": "请重新登录", "data": {}})).unwrap_err();
    assert!(matches!(e, AppError::Unauthorized(ref m) if m == "请重新登录"));
    assert!(matches!(
        unwrap(json!({"code": 40000, "message": "x", "data": {}})),
        Err(AppError::Api { code: 40000, .. })
    ));
    assert_eq!(unwrap(json!({"code": 0, "data": 1})).unwrap(), json!(1));
}

#[test]
fn dm_repeat_delete_is_settled() {
    assert!(dm_delete_result(&json!({"code": 40001, "message": "", "data": {}})).is_ok());
    let e = dm_delete_result(&json!({"code": 40000, "message": "", "data": {}})).unwrap_err();
    assert!(matches!(e, AppError::Api { code: 40000, ref message } if message == "请求被拒绝"));
    assert_eq!(e.kind(), crate::error::ErrorKind::Rejected);
    assert!(matches!(
        dm_delete_result(&Value::Null),
        Err(AppError::Api { code: 400, .. })
    ));
}

#[test]
fn reaction_already_settled_is_success() {
    let api = |m: &str| AppError::Api {
        code: 40000,
        message: m.into(),
    };
    assert!(reaction_settled(true, &api("你已经点过该表情")));
    assert!(reaction_settled(false, &api("该reaction不存在")));
    assert!(!reaction_settled(false, &api("你已经点过该表情")));
    assert!(!reaction_settled(true, &api("该reaction不存在")));
    assert!(!reaction_settled(true, &api("表情无效")));
    assert!(!reaction_settled(
        true,
        &AppError::Api {
            code: 40012,
            message: "你已经点过该表情".into()
        }
    ));
}

#[test]
fn personal_emoji_detection() {
    assert!(super::is_personal_emoji("1/22/abc"));
    assert!(!super::is_personal_emoji("100/abc"));
    assert!(!super::is_personal_emoji("👍"));
}
