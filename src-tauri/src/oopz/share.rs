use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::api::{OopzApi, parse_rtc_binding};
use super::cache::{CachedPerson, OopzCache};
use crate::error::{AppError, AppResult};
use crate::share::signaling::{
    LiveGrant, RoomCredentials, ShareSignaling, Tier, Vendor, ViewerInfo, ViewerProtocol,
    WatchGrant,
};

const MISSING_PID_TTL: Duration = Duration::from_secs(60);
const LIMIT_QUERY_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) struct OopzShareSignaling {
    api: OopzApi,
    cache: OopzCache,
    area_id: String,
    self_pid: String,
    last_tier: Mutex<Option<Tier>>,
    missing_pids: Mutex<HashMap<String, Instant>>,
}

impl OopzShareSignaling {
    pub(crate) fn new(api: OopzApi, cache: OopzCache, area_id: String, self_pid: String) -> Self {
        Self {
            api,
            cache,
            area_id,
            self_pid,
            last_tier: Mutex::new(None),
            missing_pids: Mutex::new(HashMap::new()),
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
            if let Some((uid, resolved)) = remember_oopz_person(&self.cache, item)
                && uid == liver
                && !resolved.is_empty()
            {
                return Ok(resolved);
            }
        }
        Err(AppError::Other("无法获取主播数值标识".into()))
    }

    fn cache_lookup_viewer(&self, pid: &str) -> Option<ViewerInfo> {
        let person = self
            .cache
            .uid_for_common(pid)
            .and_then(|uid| self.cache.person(&uid))
            .or_else(|| self.cache.person(pid))?;
        Some(ViewerInfo {
            id: person.uid,
            name: (!person.name.is_empty()).then_some(person.name),
            avatar: (!person.avatar.is_empty()).then_some(person.avatar),
        })
    }

    fn uncached_missing_pids(&self, ordered: &[String], now: Instant) -> Vec<String> {
        let mut missing = Vec::new();
        if let Ok(mut neg) = self.missing_pids.lock() {
            neg.retain(|_, exp| *exp > now);
            for pid in ordered {
                if self.cache_lookup_viewer(pid).is_some() {
                    neg.remove(pid);
                } else if !neg.contains_key(pid) {
                    missing.push(pid.clone());
                }
            }
        } else {
            for pid in ordered {
                if self.cache_lookup_viewer(pid).is_none() {
                    missing.push(pid.clone());
                }
            }
        }
        missing
    }

    fn update_missing_pids(&self, queried: &[String], now: Instant) {
        if let Ok(mut neg) = self.missing_pids.lock() {
            neg.retain(|_, exp| *exp > now);
            for pid in queried {
                if self.cache_lookup_viewer(pid).is_some() {
                    neg.remove(pid);
                } else {
                    neg.insert(pid.clone(), now + MISSING_PID_TTL);
                }
            }
        }
    }

    fn build_cached_snapshot(&self, ordered: &[String]) -> Vec<ViewerInfo> {
        let mut out = Vec::with_capacity(ordered.len());
        let mut resolved_seen = HashSet::with_capacity(ordered.len());
        for pid in ordered {
            let info = self.cache_lookup_viewer(pid).unwrap_or_else(|| ViewerInfo {
                id: pid.clone(),
                name: None,
                avatar: None,
            });
            if resolved_seen.insert(info.id.clone()) {
                out.push(info);
            }
        }
        out
    }

    fn spawn_refresh_live_audience_limit(
        &self,
        channel_id: &str,
        user_id: &str,
        expected: (u64, u64),
    ) {
        let api = self.api.clone();
        let cache = self.cache.clone();
        let area_id = self.area_id.clone();
        let channel = channel_id.to_owned();
        let uid = user_id.to_owned();
        tokio::spawn(async move {
            let Ok(Ok(data)) = tokio::time::timeout(
                LIMIT_QUERY_TIMEOUT,
                api.voice_members_by_channels(&area_id, std::slice::from_ref(&channel)),
            )
            .await
            else {
                return;
            };
            if let Some(limit) = extract_member_people_limit(&data, &channel, &uid) {
                let _ = cache.set_live_audience_limit_if_version(&channel, &uid, limit, expected);
            }
        });
    }
}

fn normalize_ids(ids: &[String]) -> Vec<String> {
    let mut ordered = Vec::with_capacity(ids.len());
    let mut raw_seen = HashSet::with_capacity(ids.len());
    for raw in ids {
        if !raw.is_empty() && raw_seen.insert(raw.as_str()) {
            ordered.push(raw.clone());
        }
    }
    ordered
}

fn extract_member_people_limit(data: &Value, channel_id: &str, user_id: &str) -> Option<u32> {
    let rows = data.get("channelMembers")?.get(channel_id)?.as_array()?;
    rows.iter()
        .find(|row| str_val(row.get("uid")) == user_id)
        .filter(|row| {
            str_val(row.get("screenSharingState"))
                .trim()
                .eq_ignore_ascii_case("OPEN")
        })
        .and_then(parse_people_limit)
}

fn remember_oopz_person(cache: &OopzCache, item: &Value) -> Option<(String, String)> {
    let uid = str_val(item.get("uid"));
    if uid.is_empty() {
        return None;
    }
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
    cache.remember_person(CachedPerson {
        uid: uid.clone(),
        pid,
        common_id: cid,
        name,
        avatar,
        bot,
        system,
    });
    Some((uid, resolved))
}

fn parse_people_limit(v: &Value) -> Option<u32> {
    match v.get("peopleLimit") {
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|x| u32::try_from(x).ok())
            .filter(|&x| x > 0),
        Some(Value::String(s)) => s.trim().parse::<u32>().ok().filter(|&x| x > 0),
        _ => None,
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
        user_id: &str,
        tier: Tier,
        _vendor: Vendor,
    ) -> AppResult<LiveGrant> {
        let (w, h, fps, max_bitrate) = Self::tier_dims(tier);
        let data = self
            .api
            .screen_sharing_sign("SEND", channel_id, w * h, fps, &self.self_pid, None)
            .await?;
        let credentials = parse_sign_credentials(&data)?;
        let saved = self
            .api
            .screen_sharing_state_save(&self.area_id, channel_id, "OPEN", fps, &format!("{w}x{h}"))
            .await?;
        if let Some(limit) = parse_people_limit(&saved).or_else(|| parse_people_limit(&data)) {
            self.cache
                .set_live_audience_limit(channel_id, user_id, limit);
        }
        let ver = self
            .cache
            .bump_live_audience_limit_version(channel_id, user_id);
        self.spawn_refresh_live_audience_limit(channel_id, user_id, ver);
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

    async fn update_live(&self, channel_id: &str, user_id: &str, tier: Tier) -> AppResult<u64> {
        let (w, h, fps, max_bitrate) = Self::tier_dims(tier);
        let _ = self
            .api
            .screen_sharing_sign("SEND", channel_id, w * h, fps, &self.self_pid, None)
            .await?;
        let saved = self
            .api
            .screen_sharing_state_save(&self.area_id, channel_id, "OPEN", fps, &format!("{w}x{h}"))
            .await?;
        if let Some(limit) = parse_people_limit(&saved) {
            self.cache
                .set_live_audience_limit(channel_id, user_id, limit);
        }
        let ver = self
            .cache
            .bump_live_audience_limit_version(channel_id, user_id);
        self.spawn_refresh_live_audience_limit(channel_id, user_id, ver);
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

    async fn stop_live(&self, channel_id: &str, user_id: &str) -> AppResult<()> {
        self.cache.set_live_audience_limit(channel_id, user_id, 0);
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

    fn viewer_protocol(&self) -> ViewerProtocol {
        ViewerProtocol::OopzDataStream
    }

    fn audience_limit(&self, channel_id: &str, user_id: &str) -> u32 {
        self.cache.live_audience_limit(channel_id, user_id)
    }

    fn cached_viewers(&self, ids: &[String]) -> (Vec<ViewerInfo>, bool) {
        let ordered = normalize_ids(ids);
        let missing = self.uncached_missing_pids(&ordered, Instant::now());
        (self.build_cached_snapshot(&ordered), !missing.is_empty())
    }

    async fn resolve_viewers(&self, ids: &[String]) -> Vec<ViewerInfo> {
        let ordered = normalize_ids(ids);
        let missing = self.uncached_missing_pids(&ordered, Instant::now());
        if !missing.is_empty()
            && let Ok(val) = self.api.person_infos_by_common(&missing).await
        {
            if let Value::Array(arr) = val {
                for item in &arr {
                    remember_oopz_person(&self.cache, item);
                }
            }
            self.update_missing_pids(&missing, Instant::now());
        }
        self.build_cached_snapshot(&ordered)
    }
}

#[cfg(test)]
mod tests;
