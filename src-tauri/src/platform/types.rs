use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Category,
    Text,
    Voice,
    Article,
    Radio,
    Unknown,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleKind {
    Owner,
    Everyone,
    #[default]
    Custom,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzChannelAccess {
    pub access_enabled: bool,
    pub text_control_enabled: bool,
    pub text_roles: Vec<i64>,
    pub voice_control_enabled: bool,
    pub voice_roles: Vec<i64>,
    pub article_control_enabled: bool,
    pub article_roles: Vec<i64>,
    pub text_gap_second: i64,
    pub article_gap_second: i64,
    pub comment_gap_second: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voice_quality: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voice_delay: String,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub raw_type: i64,
    pub parent_id: Option<String>,
    pub level: i64,
    pub limit: u64,
    pub overwrites: Vec<Overwrite>,
    pub user_overwrites: Vec<UserOverwrite>,
    pub has_password: bool,
    pub permission_sync: bool,
    pub users: Vec<VoiceUser>,
    pub preview: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub home: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub temp: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub raw_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub topic: String,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub slow_mode: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub slow_mode_reply: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voice_quality: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub default_layout: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub sort_order: i64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_private: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oopz_access: Option<OopzChannelAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceUser {
    pub id: String,
    pub username: String,
    pub nickname: String,
    pub identify_num: String,
    pub avatar: String,
    pub live: Option<LiveInfo>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub common_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveInfo {
    pub resolution: u32,
    pub frame_rate: u32,
    pub start_time: i64,
    pub audience_count: u32,
    pub audience_limit: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overwrite {
    pub role_id: i64,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserOverwrite {
    pub user_id: String,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub id: i64,
    pub name: String,
    pub color: u32,
    pub position: i64,
    pub hoist: bool,
    pub permissions: u64,
    pub kind: RoleKind,
    pub rank: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuildAccess {
    pub guild_id: String,
    pub owner_id: String,
    pub master: bool,
    pub my_roles: Vec<i64>,
    pub roles: Vec<Role>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub private_channels: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default_channel_id: String,
    pub everyone_role_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_role_id: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub privilege_keys: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system_group_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Game,
    Application,
    Music,
    TalkRoom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberActivity {
    pub kind: ActivityKind,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub username: String,
    pub nickname: String,
    pub identify_num: String,
    pub avatar: String,
    pub online: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mobile_online: bool,
    pub bot: bool,
    pub roles: Vec<i64>,
    pub color: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub common_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<MemberActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hoist_role_id: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hoist_role_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberPage {
    pub items: Vec<Member>,
    pub page: u32,
    pub page_total: u32,
    pub total: u64,
    pub online: u64,
    pub offline: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub group_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub items: Vec<Value>,
    pub page_total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct History {
    pub items: Vec<Value>,
    pub end: bool,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmUser {
    pub id: String,
    pub username: String,
    pub nickname: String,
    pub identify_num: String,
    pub avatar: String,
    pub online: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mobile_online: bool,
    pub bot: bool,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmChat {
    pub code: String,
    pub target: DmUser,
    pub preview: String,
    pub latest_at: i64,
    pub read_at: i64,
    pub unread: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmPage {
    pub items: Vec<DmChat>,
    pub page: u32,
    pub page_total: u32,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_type: Option<String>,
}

impl Asset {
    #[must_use]
    pub fn with_url(url: String) -> Self {
        Self {
            url,
            width: None,
            height: None,
            file_key: None,
            file_size: None,
            hash: None,
            display_name: None,
            animated: None,
            attachment_type: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmSent {
    pub id: String,
    pub code: String,
    pub create_at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub raw_timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageLocation {
    pub id: String,
    pub channel_id: String,
    pub create_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelUnread {
    pub guild_id: String,
    pub channel_id: String,
    pub unread: bool,
    pub mentions: u32,
    pub read_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmojiItem {
    pub id: String,
    pub name: String,
    pub animated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuildEmojis {
    pub guild_id: String,
    pub name: String,
    pub icon: String,
    pub items: Vec<EmojiItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EmojiSet {
    pub guilds: Vec<GuildEmojis>,
    pub personal: Vec<EmojiItem>,
    pub personal_failed: bool,
    pub joined: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadyKind {
    New,
    Resumed,
    Rebuilt,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GatewayEvent {
    Ready { session_id: String, kind: ReadyKind },
    Event(Value),
    Disconnected { reason: String, retry_in: Duration },
    Expired(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuildFolderEntry {
    pub id: String,
    pub name: String,
    pub color: Option<u32>,
    pub guild_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfileActivity {
    pub kind: ActivityKind,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub elapsed: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfileRole {
    pub id: i64,
    pub name: String,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub color: u32,
    pub position: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfileGuild {
    pub guild_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_guild: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_owner: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<UserProfileRole>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub role_ids: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<i64>,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub id: String,
    pub platform: super::Platform,
    pub username: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nickname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub identify_num: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub public_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub avatar: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub banner: String,
    pub online: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mobile_online: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bio: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub joined_platform_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<UserProfileActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild: Option<UserProfileGuild>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageContext {
    #[serde(default)]
    pub guild_id: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub raw_timestamp: Option<String>,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub anchor_id: Option<String>,
}
