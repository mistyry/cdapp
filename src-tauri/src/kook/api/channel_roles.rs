use serde::Serialize;
use serde_json::{Value, json};

use super::super::model::{Overwrite, id_str};
use super::channel::{bits_of, int_of, valid_kook_id};
use super::{Api, invalidate_guild_view};
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KookUserOverwriteItem {
    pub user_id: String,
    pub username: String,
    pub nickname: String,
    pub identify_num: String,
    pub avatar: String,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KookChannelPerms {
    pub permission_sync: bool,
    pub overwrites: Vec<Overwrite>,
    pub user_overwrites: Vec<KookUserOverwriteItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KookOverwriteUpdated {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KookMemberCandidate {
    pub id: String,
    pub username: String,
    pub nickname: String,
    pub identify_num: String,
    pub avatar: String,
    pub bot: bool,
}

enum Target<'a> {
    Role(i64),
    User(&'a str),
}

fn parse_target(role_id: Option<i64>, user_id: Option<&str>) -> AppResult<Target<'_>> {
    let user = user_id.map(str::trim).filter(|s| !s.is_empty());
    match (role_id, user) {
        (Some(rid), None) => Ok(Target::Role(rid)),
        (None, Some(uid)) => Ok(Target::User(valid_kook_id(uid, "用户 ID")?)),
        _ => Err(AppError::Other("请指定角色 ID 或用户 ID".into())),
    }
}

fn str_of(v: Option<&Value>, key: &str) -> String {
    v.and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn parse_channel_perms(v: &Value, default_sync: bool) -> KookChannelPerms {
    let permission_sync = v
        .get("permission_sync")
        .map_or(default_sync, |x| int_of(Some(x)).unwrap_or(0) != 0);
    let overwrites = v
        .get("permission_overwrites")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|o| {
                    Some(Overwrite {
                        role_id: int_of(o.get("role_id"))?,
                        allow: bits_of(o.get("allow")),
                        deny: bits_of(o.get("deny")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let user_overwrites = v
        .get("permission_users")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|o| {
                    let user = o.get("user").filter(|u| u.is_object());
                    let user_id = id_str(o.get("user_id"))
                        .or_else(|| id_str(user.and_then(|u| u.get("id"))))?;
                    let pick = |key: &str| {
                        let s = str_of(user, key);
                        if s.is_empty() {
                            str_of(Some(o), key)
                        } else {
                            s
                        }
                    };
                    Some(KookUserOverwriteItem {
                        user_id,
                        username: pick("username"),
                        nickname: pick("nickname"),
                        identify_num: pick("identify_num"),
                        avatar: pick("avatar"),
                        allow: bits_of(o.get("allow")),
                        deny: bits_of(o.get("deny")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    KookChannelPerms {
        permission_sync,
        overwrites,
        user_overwrites,
    }
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn channel_roles(&self, channel_id: &str) -> AppResult<KookChannelPerms> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        let raw = self
            .get_v2("/api/v2/channel-roles", &[("channel_id", cid)])
            .await?;
        Ok(parse_channel_perms(&raw, false))
    }

    pub async fn create_channel_role(
        &self,
        channel_id: &str,
        role_id: Option<i64>,
        user_id: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        let body = match parse_target(role_id, user_id)? {
            Target::Role(rid) => json!({ "channel_id": cid, "role_id": rid }),
            Target::User(uid) => json!({ "channel_id": cid, "user_id": uid }),
        };
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        self.post_v2("/api/v2/channel-roles", &body).await?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        Ok(())
    }

    pub async fn update_channel_role(
        &self,
        channel_id: &str,
        role_id: Option<i64>,
        user_id: Option<&str>,
        allow: u64,
        deny: u64,
        guild_id: Option<&str>,
    ) -> AppResult<KookOverwriteUpdated> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        let clean_allow = allow & !deny;
        let target = parse_target(role_id, user_id)?;
        let body = match target {
            Target::Role(rid) => json!({ "role_id": rid, "allow": clean_allow, "deny": deny }),
            Target::User(uid) => json!({ "user_id": uid, "allow": clean_allow, "deny": deny }),
        };
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channel-roles/{cid}");
        let raw = self.patch_v2(&path, Some(&body)).await?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let resp_allow = raw.get("allow").map_or(clean_allow, |v| bits_of(Some(v)));
        let resp_deny = raw.get("deny").map_or(deny, |v| bits_of(Some(v)));
        Ok(match target {
            Target::Role(rid) => KookOverwriteUpdated {
                role_id: Some(rid),
                user_id: None,
                allow: resp_allow,
                deny: resp_deny,
            },
            Target::User(uid) => KookOverwriteUpdated {
                role_id: None,
                user_id: Some(uid.to_owned()),
                allow: resp_allow,
                deny: resp_deny,
            },
        })
    }

    pub async fn delete_channel_role(
        &self,
        channel_id: &str,
        role_id: Option<i64>,
        user_id: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        let body = match parse_target(role_id, user_id)? {
            Target::Role(0) => {
                return Err(AppError::Other("不能删除全体成员的权限覆写".into()));
            }
            Target::Role(rid) => json!({ "role_id": rid }),
            Target::User(uid) => json!({ "user_id": uid }),
        };
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channel-roles/{cid}");
        self.delete_v2(&path, Some(&body)).await?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        Ok(())
    }

    pub async fn sync_channel_roles(
        &self,
        channel_id: &str,
        guild_id: Option<&str>,
    ) -> AppResult<KookChannelPerms> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channel-roles/sync/{cid}");
        let raw = self.patch_v2::<Value>(&path, None).await?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        Ok(parse_channel_perms(&raw, true))
    }

    pub async fn search_guild_members(
        &self,
        guild_id: &str,
        search: &str,
        page: u32,
    ) -> AppResult<Vec<KookMemberCandidate>> {
        let gid = valid_kook_id(guild_id, "服务器 ID")?;
        let page_str = page.max(1).to_string();
        let trimmed = search.trim();
        let mut query = vec![
            ("guild_id", gid),
            ("page", page_str.as_str()),
            ("page_size", "20"),
        ];
        if !trimmed.is_empty() {
            query.push(("search", trimmed));
        }
        let data = self.get("/api/v3/guild/user-list", &query).await?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        Ok(items
            .iter()
            .filter_map(|item| {
                Some(KookMemberCandidate {
                    id: id_str(item.get("id"))?,
                    username: str_of(Some(item), "username"),
                    nickname: str_of(Some(item), "nickname"),
                    identify_num: str_of(Some(item), "identify_num"),
                    avatar: str_of(Some(item), "avatar"),
                    bot: item.get("bot").and_then(Value::as_bool).unwrap_or(false),
                })
            })
            .collect())
    }
}
