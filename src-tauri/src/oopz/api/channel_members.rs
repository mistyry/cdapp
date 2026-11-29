use std::collections::{HashMap, HashSet};

use reqwest::Method;
use serde_json::Value;

use super::super::cache::{CachedPerson, OopzCache};
use super::OopzApi;
use super::channel_setting::{OopzMemberItem, str_of};
use crate::error::{AppError, AppResult};

fn str_any(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(Value::as_str)
            && !s.is_empty()
        {
            return s.to_owned();
        }
    }
    String::new()
}

fn extract_member_rows(data: &Value) -> &[Value] {
    if let Some(arr) = data.as_array() {
        return arr.as_slice();
    }
    for key in ["members", "list", "items", "persons", "records"] {
        if let Some(arr) = data.get(key).and_then(Value::as_array) {
            return arr.as_slice();
        }
    }
    &[]
}

fn parse_member_item(row: &Value) -> Option<OopzMemberItem> {
    let uid = str_any(row, &["uid", "person", "id"]);
    if uid.is_empty() {
        return None;
    }
    let pid = str_any(row, &["pid", "userCommonId"]);
    Some(OopzMemberItem {
        uid,
        name: str_any(row, &["name", "username"]),
        nickname: str_any(
            row,
            &["nickname", "nickName", "areaNickname", "areaNickName"],
        ),
        pid,
        avatar: str_of(row, "avatar"),
    })
}

fn cache_and_index_persons(
    cache: &OopzCache,
    persons_res: Option<Value>,
) -> HashMap<String, OopzMemberItem> {
    let mut fetched = HashMap::new();
    let Some(Value::Array(rows)) = persons_res else {
        return fetched;
    };
    for row in rows {
        let uid = str_of(&row, "uid");
        if uid.is_empty() {
            continue;
        }
        let pid = str_of(&row, "pid");
        let common_id = {
            let c = str_of(&row, "userCommonId");
            if c.is_empty() { pid.clone() } else { c }
        };
        let resolved_pid = if pid.is_empty() {
            common_id.clone()
        } else {
            pid.clone()
        };
        let name = str_of(&row, "name");
        let avatar = str_of(&row, "avatar");
        cache.remember_person(CachedPerson {
            uid: uid.clone(),
            pid,
            common_id,
            name: name.clone(),
            avatar: avatar.clone(),
            bot: false,
            system: false,
        });
        fetched.insert(
            uid.clone(),
            OopzMemberItem {
                uid,
                name,
                nickname: String::new(),
                pid: resolved_pid,
                avatar,
            },
        );
    }
    fetched
}

fn parse_nicknames(nicks_res: Option<&Value>) -> HashMap<String, String> {
    let mut nicks = HashMap::new();
    if let Some(obj) = nicks_res
        .and_then(|v| v.get("nicknames"))
        .and_then(Value::as_object)
    {
        for (uid, val) in obj {
            if let Some(nick) = val.as_str().filter(|s| !s.is_empty()) {
                nicks.insert(uid.clone(), nick.to_owned());
            }
        }
    }
    nicks
}

fn assemble_member_item(
    uid: String,
    cache: &OopzCache,
    fetched: &mut HashMap<String, OopzMemberItem>,
    nicks: &mut HashMap<String, String>,
) -> OopzMemberItem {
    let nickname = nicks.remove(&uid).unwrap_or_default();
    if let Some(mut item) = fetched.remove(&uid) {
        item.nickname = nickname;
        return item;
    }
    if let Some(cached) = cache.person(&uid) {
        return OopzMemberItem {
            uid,
            name: cached.name,
            nickname,
            pid: if cached.pid.is_empty() {
                cached.common_id
            } else {
                cached.pid
            },
            avatar: cached.avatar,
        };
    }
    OopzMemberItem {
        uid,
        name: String::new(),
        nickname,
        pid: String::new(),
        avatar: String::new(),
    }
}

fn merge_hydrated_member(item: &mut OopzMemberItem, hydrated: OopzMemberItem) {
    if item.name.is_empty() {
        item.name = hydrated.name;
    }
    if item.nickname.is_empty() {
        item.nickname = hydrated.nickname;
    }
    if item.pid.is_empty() {
        item.pid = hydrated.pid;
    }
    if item.avatar.is_empty() {
        item.avatar = hydrated.avatar;
    }
}

impl OopzApi {
    pub(super) async fn hydrate_member_items(
        &self,
        cache: &OopzCache,
        area: Option<&str>,
        uids: &[String],
    ) -> Vec<OopzMemberItem> {
        if uids.is_empty() {
            return Vec::new();
        }
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for uid in uids {
            if uid.is_empty() || !seen.insert(uid.as_str()) {
                continue;
            }
            unique.push(uid.clone());
            if cache.person(uid).is_none_or(|p| {
                p.name.is_empty()
                    || p.avatar.is_empty()
                    || (p.pid.is_empty() && p.common_id.is_empty())
            }) {
                missing.push(uid.clone());
            }
        }
        let area_clean = area.map(str::trim).filter(|s| !s.is_empty());
        let (persons_res, nicks_res) = tokio::join!(
            async {
                if missing.is_empty() {
                    None
                } else {
                    self.person_infos(&missing).await.ok()
                }
            },
            async {
                match area_clean {
                    Some(a) => self.user_area_nicknames(a, &unique).await.ok(),
                    None => None,
                }
            }
        );
        let mut fetched = cache_and_index_persons(cache, persons_res);
        let mut nicks = parse_nicknames(nicks_res.as_ref());
        unique
            .into_iter()
            .map(|uid| assemble_member_item(uid, cache, &mut fetched, &mut nicks))
            .collect()
    }

    pub(crate) async fn search_private_members(
        &self,
        cache: &OopzCache,
        area: &str,
        keyword: &str,
        page: u32,
    ) -> AppResult<Vec<OopzMemberItem>> {
        let area = area.trim();
        if area.is_empty() {
            return Err(AppError::Other("域 ID 不能为空".into()));
        }
        let page_str = page.max(1).to_string();
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area)
            .append_pair("keyword", keyword.trim())
            .append_pair("page", &page_str)
            .finish();
        let target = format!("/area/v3/search/areaPrivateSettingMembers?{query}");
        let data = self.send_json(Method::GET, &target, None).await?;
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut missing_uids = Vec::new();
        for row in extract_member_rows(&data) {
            if let Some(item) = parse_member_item(row)
                && seen.insert(item.uid.clone())
            {
                if item.name.is_empty() || item.avatar.is_empty() || item.pid.is_empty() {
                    missing_uids.push(item.uid.clone());
                }
                items.push(item);
            }
        }
        if !missing_uids.is_empty() {
            let mut hydrated: HashMap<String, OopzMemberItem> = self
                .hydrate_member_items(cache, Some(area), &missing_uids)
                .await
                .into_iter()
                .map(|m| (m.uid.clone(), m))
                .collect();
            for item in &mut items {
                if let Some(h) = hydrated.remove(&item.uid) {
                    merge_hydrated_member(item, h);
                }
            }
        }
        for item in &items {
            if item.name.is_empty() && item.nickname.is_empty() && item.avatar.is_empty() {
                continue;
            }
            let name = if item.name.is_empty() {
                item.nickname.clone()
            } else {
                item.name.clone()
            };
            cache.remember_person_missing(CachedPerson {
                uid: item.uid.clone(),
                pid: item.pid.clone(),
                common_id: item.pid.clone(),
                name,
                avatar: item.avatar.clone(),
                bot: false,
                system: false,
            });
        }
        Ok(items)
    }
}
