use std::sync::Mutex;

use serde_json::Value;

use super::api::{OopzApi, parse_rtc_binding};
use super::cache::{CachedPerson, OopzCache};
use crate::error::{AppError, AppResult};
use crate::share::signaling::{
    LiveGrant, RoomCredentials, ShareSignaling, Tier, Vendor, WatchGrant,
};

pub(crate) struct OopzShareSignaling {
    api: OopzApi,
    cache: OopzCache,
    area_id: String,
    self_pid: String,
    last_tier: Mutex<Option<Tier>>,
}

impl OopzShareSignaling {
    pub(crate) fn new(api: OopzApi, cache: OopzCache, area_id: String, self_pid: String) -> Self {
        Self {
            api,
            cache,
            area_id,
            self_pid,
            last_tier: Mutex::new(None),
        }
    }

    fn tier_dims(tier: Tier) -> (u32, u32, u32, u64) {
        let (w, h, bitrate) = match tier.resolution {
            1080 => (1920, 1080, 4_000_000),
            720 => (1280, 720, 2_000_000),
            _ => (640, 360, 1_200_000),
        };
        let fps = if tier.frame_rate == 0 {
            15
        } else {
            tier.frame_rate
        };
        (w, h, fps, bitrate)
    }

    async fn resolve_anchor_pid(&self, liver: &str) -> AppResult<String> {
        if !liver.is_empty() && liver.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(liver.to_owned());
        }
        if let Some(p) = self.cache.person(liver) {
            let pid = if p.common_id.is_empty() {
                p.pid
            } else {
                p.common_id
            };
            if !pid.is_empty() {
                return Ok(pid);
            }
        }
        let info = self.api.person_infos(&[liver.to_owned()]).await?;
        let arr = info
            .as_array()
            .ok_or_else(|| AppError::Format("主播信息格式异常".into()))?;
        for item in arr {
            let uid = str_val(item.get("uid"));
            let pid = str_val(item.get("pid"));
            let cid = str_val(item.get("userCommonId"));
            let name = str_val(item.get("name"));
            let avatar = str_val(item.get("avatar"));
            let resolved = if cid.is_empty() {
                pid.clone()
            } else {
                cid.clone()
            };
            let person_type = str_val(item.get("personType"));
            let bot = item
                .get("isRobot")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || person_type.eq_ignore_ascii_case("ROBOT");
            let system = person_type.eq_ignore_ascii_case("SERVICE");
            if !uid.is_empty() {
                self.cache.remember_person(CachedPerson {
                    uid: uid.clone(),
                    pid,
                    common_id: cid,
                    name,
                    avatar,
                    bot,
                    system,
                });
            }
            if uid == liver && !resolved.is_empty() {
                return Ok(resolved);
            }
        }
        Err(AppError::Other("无法获取主播数值标识".into()))
    }
}

fn str_val(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn parse_sign_credentials(v: &Value) -> AppResult<RoomCredentials> {
    let token = str_val(v.get("signPid"));
    let channel_name = str_val(v.get("roomId"));
    if token.is_empty() || channel_name.is_empty() {
        return Err(AppError::Format("屏幕共享信令缺少凭证".into()));
    }
    let binding = parse_rtc_binding(&token)?;
    Ok(RoomCredentials {
        app_id: binding.app_id,
        channel_name,
        token,
    })
}

#[async_trait::async_trait]
impl ShareSignaling for OopzShareSignaling {
    async fn start_live(
        &self,
        channel_id: &str,
        _user_id: &str,
        tier: Tier,
        _vendor: Vendor,
    ) -> AppResult<LiveGrant> {
        let (w, h, fps, max_bitrate) = Self::tier_dims(tier);
        let data = self
            .api
            .screen_sharing_sign("SEND", channel_id, w * h, fps, &self.self_pid, None)
            .await?;
        let credentials = parse_sign_credentials(&data)?;
        self.api
            .screen_sharing_state_save(&self.area_id, channel_id, "OPEN", fps, &format!("{w}x{h}"))
            .await?;
        if let Ok(mut g) = self.last_tier.lock() {
            *g = Some(tier);
        }
        Ok(LiveGrant {
            vendor: Vendor::Agora,
            max_bitrate,
            credentials,
            rtc_user_id: Some(self.self_pid.clone()),
        })
    }

    async fn update_live(&self, channel_id: &str, _user_id: &str, tier: Tier) -> AppResult<u64> {
        let (w, h, fps, max_bitrate) = Self::tier_dims(tier);
        let _ = self
            .api
            .screen_sharing_sign("SEND", channel_id, w * h, fps, &self.self_pid, None)
            .await?;
        self.api
            .screen_sharing_state_save(&self.area_id, channel_id, "OPEN", fps, &format!("{w}x{h}"))
            .await?;
        if let Ok(mut g) = self.last_tier.lock() {
            *g = Some(tier);
        }
        Ok(max_bitrate)
    }

    async fn refresh_live(&self, channel_id: &str, _vendor: Vendor) -> AppResult<RoomCredentials> {
        let tier = self.last_tier.lock().ok().and_then(|g| *g).unwrap_or(Tier {
            resolution: 360,
            frame_rate: 15,
            mode: 0,
        });
        let (w, h, fps, _) = Self::tier_dims(tier);
        let data = self
            .api
            .screen_sharing_sign("SEND", channel_id, w * h, fps, &self.self_pid, None)
            .await?;
        parse_sign_credentials(&data)
    }

    async fn stop_live(&self, channel_id: &str, _user_id: &str) -> AppResult<()> {
        let tier = self.last_tier.lock().ok().and_then(|g| *g).unwrap_or(Tier {
            resolution: 360,
            frame_rate: 15,
            mode: 0,
        });
        let (w, h, fps, _) = Self::tier_dims(tier);
        self.api
            .screen_sharing_state_save(&self.area_id, channel_id, "CLOSE", fps, &format!("{w}x{h}"))
            .await?;
        Ok(())
    }

    async fn start_watch(&self, channel_id: &str, liver: &str) -> AppResult<WatchGrant> {
        let anchor_pid = self.resolve_anchor_pid(liver).await?;
        let data = self
            .api
            .screen_sharing_sign(
                "RECEIVE",
                channel_id,
                1,
                30,
                &self.self_pid,
                Some(&anchor_pid),
            )
            .await?;
        let credentials = parse_sign_credentials(&data)?;
        Ok(WatchGrant {
            vendor: Vendor::Agora,
            credentials,
            rtc_user_id: Some(self.self_pid.clone()),
            rtc_liver: Some(anchor_pid),
        })
    }

    async fn refresh_watch(&self, channel_id: &str, liver: &str) -> AppResult<RoomCredentials> {
        Ok(self.start_watch(channel_id, liver).await?.credentials)
    }
}
