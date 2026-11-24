#[cfg(any(windows, test))]
use std::io::Read;

#[cfg(any(windows, test))]
use base64::Engine as _;
#[cfg(any(windows, test))]
use base64::engine::general_purpose::STANDARD as B64;
#[cfg(any(windows, test))]
use flate2::read::ZlibDecoder;
use reqwest::Method;
use serde_json::{Value, json};

use super::OopzApi;
#[cfg(any(windows, test))]
use super::RtcBinding;
#[cfg(any(windows, test))]
use crate::error::AppError;
use crate::error::AppResult;

impl OopzApi {
    #[cfg(windows)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn enter_channel(
        &self,
        kind: &str,
        area_id: &str,
        channel_id: &str,
        from_channel: &str,
        from_area: &str,
        password: &str,
        pid: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "type": kind,
            "area": area_id,
            "channel": channel_id,
            "fromChannel": from_channel,
            "fromArea": from_area,
            "password": password,
            "sign": 1,
            "pid": pid
        }))?;
        self.send_json(Method::POST, "/area/v2/channel/enter", Some(&body))
            .await
    }

    pub(crate) async fn remove_from_channel(
        &self,
        area_id: &str,
        channel_id: &str,
        target_uid: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("channel", channel_id)
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/removeFromChannel?{query}");
        self.send_json(Method::DELETE, &target, None).await
    }

    pub(crate) async fn drag_into(
        &self,
        area_id: &str,
        from_channel: &str,
        to_channel: &str,
        target_uid: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "channel": from_channel,
            "toChannel": to_channel,
            "target": target_uid
        }))?;
        self.send_json(
            Method::PUT,
            "/client/v1/area/v1/member/v1/dragInto",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn disable_voice_selector(&self) -> AppResult<Value> {
        self.send_json(
            Method::GET,
            "/client/v1/list/v1/area/v1/disableVoiceSelector",
            None,
        )
        .await
    }

    pub(crate) async fn disable_voice(
        &self,
        area_id: &str,
        target_uid: &str,
        interval_id: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("target", target_uid)
            .append_pair("intervalId", interval_id)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/disableVoice?{query}");
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "target": target_uid,
            "intervalId": interval_id
        }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    pub(crate) async fn recover_voice(&self, area_id: &str, target_uid: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/recoverVoice?{query}");
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "target": target_uid
        }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    #[cfg(windows)]
    pub(crate) async fn screen_sharing_sign(
        &self,
        opt_type: &str,
        channel_id: &str,
        dimensions: u32,
        framerate: u32,
        pid: &str,
        anchor: Option<&str>,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            ser.append_pair("optType", opt_type)
                .append_pair("channel", channel_id)
                .append_pair("dimensions", &dimensions.to_string())
                .append_pair("framerate", &framerate.to_string())
                .append_pair("pid", pid);
            if let Some(a) = anchor.filter(|s| !s.is_empty()) {
                ser.append_pair("anchor", a);
            }
            ser.finish()
        };
        let target = format!("/screenSharing/v2/sign?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    #[cfg(windows)]
    pub(crate) async fn screen_sharing_state_save(
        &self,
        area_id: &str,
        channel_id: &str,
        state: &str,
        framerate: u32,
        dimensions: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "channel": channel_id,
            "state": state,
            "framerate": framerate.to_string(),
            "dimensions": dimensions
        }))?;
        self.send_json(Method::POST, "/screenSharing/v1/stateSave", Some(&body))
            .await
    }
}

#[cfg(any(windows, test))]
pub(crate) fn parse_rtc_binding(token: &str) -> AppResult<RtcBinding> {
    let encoded = token
        .strip_prefix("007")
        .ok_or_else(|| AppError::Format("RTC 令牌格式无效".into()))?;
    let compressed = B64
        .decode(encoded)
        .map_err(|_| AppError::Format("RTC 令牌解码失败".into()))?;
    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut buf = Vec::new();
    decoder
        .read_to_end(&mut buf)
        .map_err(|_| AppError::Format("RTC 令牌解压失败".into()))?;
    let mut off = 0usize;
    let read_u16 = |off: &mut usize| -> AppResult<u16> {
        let end = off
            .checked_add(2)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌数据截断".into()))?;
        let v = u16::from_le_bytes([buf[*off], buf[*off + 1]]);
        *off = end;
        Ok(v)
    };
    let read_u32 = |off: &mut usize| -> AppResult<u32> {
        let end = off
            .checked_add(4)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌数据截断".into()))?;
        let v = u32::from_le_bytes([buf[*off], buf[*off + 1], buf[*off + 2], buf[*off + 3]]);
        *off = end;
        Ok(v)
    };
    let read_str = |off: &mut usize| -> AppResult<String> {
        let len = usize::from(read_u16(off)?);
        let end = off
            .checked_add(len)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌字符串越界".into()))?;
        let s = String::from_utf8(buf[*off..end].to_vec())
            .map_err(|_| AppError::Format("RTC 令牌字符无效".into()))?;
        *off = end;
        Ok(s)
    };
    read_u16(&mut off).and_then(|len| {
        let end = off
            .checked_add(usize::from(len))
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌签名越界".into()))?;
        off = end;
        Ok(())
    })?;
    let app_id = read_str(&mut off)?;
    let issued_at = read_u32(&mut off)?;
    let expires_in = read_u32(&mut off)?;
    let _salt = read_u32(&mut off)?;
    let count = read_u16(&mut off)?;
    let mut channel = String::new();
    let mut uid = String::new();
    for _ in 0..count {
        let kind = read_u16(&mut off)?;
        let priv_count = read_u16(&mut off)?;
        for _ in 0..priv_count {
            let _k = read_u16(&mut off)?;
            let _v = read_u32(&mut off)?;
        }
        if kind != 1 {
            return Err(AppError::Format("不支持的 RTC 服务类型".into()));
        }
        let ch = read_str(&mut off)?;
        let u = read_str(&mut off)?;
        if channel.is_empty() {
            channel = ch;
            uid = u;
        }
    }
    if off != buf.len() || app_id.is_empty() {
        return Err(AppError::Format("RTC 令牌格式异常".into()));
    }
    Ok(RtcBinding {
        app_id,
        issued_at,
        expires_in,
        channel,
        uid,
    })
}
