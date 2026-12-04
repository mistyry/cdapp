use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vendor {
    #[default]
    Volc,
    Agora,
}

impl Vendor {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "volc" => Some(Self::Volc),
            "agora" => Some(Self::Agora),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tier {
    pub resolution: u32,
    pub frame_rate: u32,
    pub mode: u8,
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCredentials {
    pub app_id: String,
    pub channel_name: String,
    pub token: String,
}

impl std::fmt::Debug for RoomCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomCredentials")
            .field("app_id", &self.app_id)
            .field("channel_name", &self.channel_name)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveGrant {
    pub vendor: Vendor,
    pub max_bitrate: u64,
    pub credentials: RoomCredentials,
    pub rtc_user_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchGrant {
    pub vendor: Vendor,
    pub credentials: RoomCredentials,
    pub rtc_user_id: Option<String>,
    pub rtc_liver: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerProtocol {
    RtcPeers,
    OopzDataStream,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[async_trait::async_trait]
pub trait ShareSignaling: Send + Sync + 'static {
    /// # Errors
    ///
    /// 请求开播或解析房间凭据失败时返回错误。
    async fn start_live(
        &self,
        channel_id: &str,
        user_id: &str,
        tier: Tier,
        vendor: Vendor,
    ) -> AppResult<LiveGrant>;

    /// # Errors
    ///
    /// 请求改档失败时返回错误。
    async fn update_live(&self, channel_id: &str, user_id: &str, tier: Tier) -> AppResult<u64>;

    /// # Errors
    ///
    /// 请求续期推流令牌失败时返回错误。
    async fn refresh_live(&self, channel_id: &str, vendor: Vendor) -> AppResult<RoomCredentials>;

    /// # Errors
    ///
    /// 通知服务端停止分享失败时返回错误。
    async fn stop_live(&self, _channel_id: &str, _user_id: &str) -> AppResult<()> {
        Ok(())
    }

    /// # Errors
    ///
    /// 请求观看凭据失败时返回错误。
    async fn start_watch(&self, channel_id: &str, liver: &str) -> AppResult<WatchGrant>;

    /// # Errors
    ///
    /// 请求续期观看令牌失败时返回错误。
    async fn refresh_watch(&self, channel_id: &str, liver: &str) -> AppResult<RoomCredentials>;

    fn viewer_protocol(&self) -> ViewerProtocol {
        ViewerProtocol::RtcPeers
    }

    fn audience_limit(&self, _channel_id: &str, _user_id: &str) -> u32 {
        0
    }

    fn cached_viewers(&self, ids: &[String]) -> (Vec<ViewerInfo>, bool) {
        (
            ids.iter()
                .map(|id| ViewerInfo {
                    id: id.clone(),
                    name: None,
                    avatar: None,
                })
                .collect(),
            false,
        )
    }

    async fn resolve_viewers(&self, ids: &[String]) -> Vec<ViewerInfo> {
        self.cached_viewers(ids).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_debug_hides_token() {
        let c = RoomCredentials {
            app_id: "app".into(),
            channel_name: "room".into(),
            token: "secret-token".into(),
        };
        let dbg = format!("{c:?}");
        assert!(dbg.contains("app") && dbg.contains("room"));
        assert!(!dbg.contains("secret-token"));
    }

    #[test]
    fn vendor_parses_known_values() {
        assert_eq!(Vendor::parse("volc"), Some(Vendor::Volc));
        assert_eq!(Vendor::parse("agora"), Some(Vendor::Agora));
        assert_eq!(Vendor::parse("kook"), None);
    }
}
