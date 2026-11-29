use std::collections::HashMap;

use super::model::{Channel, GuildAccess, Overwrite, UserOverwrite};
use super::perms;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Read,
    Send,
    Connect,
}

impl Need {
    fn bits(self) -> u64 {
        match self {
            Self::Read => perms::VIEW,
            Self::Send => perms::VIEW | perms::SEND,
            Self::Connect => perms::VIEW | perms::VOICE_CONNECT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Channel,
    Access(String),
}

#[derive(Default)]
pub struct Gate {
    pub me: Option<String>,
    access: HashMap<String, GuildAccess>,
    channels: HashMap<String, (String, Channel)>,
    seq: u64,
    access_seq: HashMap<String, u64>,
    channels_seq: HashMap<String, u64>,
}

impl Gate {
    pub fn ticket(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn set_access(&mut self, guild_id: &str, a: GuildAccess, ticket: u64) {
        if !fresher(&mut self.access_seq, guild_id, ticket) {
            return;
        }
        self.access.insert(guild_id.to_owned(), a);
    }

    pub fn set_channels(&mut self, guild_id: &str, list: &[Channel], ticket: u64) {
        if !fresher(&mut self.channels_seq, guild_id, ticket) {
            return;
        }
        self.channels.retain(|_, (g, _)| g != guild_id);
        for c in list {
            self.channels
                .insert(c.id.clone(), (guild_id.to_owned(), c.clone()));
        }
    }

    pub fn retain_guilds(&mut self, ids: &std::collections::HashSet<String>) {
        self.access.retain(|g, _| ids.contains(g));
        self.channels.retain(|_, (g, _)| ids.contains(g));
    }

    fn bump_channels_seq(&mut self, guild_id: &str) {
        if guild_id.is_empty() {
            return;
        }
        let ticket = self.ticket();
        self.channels_seq.insert(guild_id.to_owned(), ticket);
    }

    pub fn upsert_channel(
        &mut self,
        guild_id: &str,
        mut channel: Channel,
        has_overwrites: bool,
        has_user_overwrites: bool,
    ) {
        if guild_id.is_empty() || channel.id.is_empty() {
            return;
        }
        if let Some((_, prev)) = self.channels.get(&channel.id) {
            if !has_overwrites {
                channel.overwrites.clone_from(&prev.overwrites);
            }
            if !has_user_overwrites {
                channel.user_overwrites.clone_from(&prev.user_overwrites);
            }
        }
        self.bump_channels_seq(guild_id);
        self.channels
            .insert(channel.id.clone(), (guild_id.to_owned(), channel));
    }

    pub fn remove_channel(&mut self, channel_id: &str) {
        let mut guild_id = self.channels.remove(channel_id).map(|(g, _)| g);
        for (g, ch) in self.channels.values_mut() {
            if ch.parent_id.as_deref() == Some(channel_id) {
                ch.parent_id = None;
                if guild_id.is_none() {
                    guild_id = Some(g.clone());
                }
            }
        }
        if let Some(gid) = guild_id {
            self.bump_channels_seq(&gid);
        }
    }

    pub fn set_channel_overwrites(
        &mut self,
        channel_id: &str,
        permission_sync: bool,
        overwrites: Vec<Overwrite>,
        user_overwrites: Vec<UserOverwrite>,
    ) {
        let Some((guild_id, ch)) = self.channels.get_mut(channel_id) else {
            return;
        };
        let gid = guild_id.clone();
        ch.permission_sync = permission_sync;
        ch.overwrites = overwrites;
        ch.user_overwrites = user_overwrites;
        self.bump_channels_seq(&gid);
    }

    pub fn patch_channel_overwrite(
        &mut self,
        channel_id: &str,
        role_id: Option<i64>,
        user_id: Option<&str>,
        allow: u64,
        deny: u64,
    ) {
        let Some((guild_id, ch)) = self.channels.get_mut(channel_id) else {
            return;
        };
        let gid = guild_id.clone();
        ch.permission_sync = false;
        if let Some(rid) = role_id {
            if let Some(existing) = ch.overwrites.iter_mut().find(|o| o.role_id == rid) {
                existing.allow = allow;
                existing.deny = deny;
            } else {
                ch.overwrites.push(Overwrite {
                    role_id: rid,
                    allow,
                    deny,
                });
            }
        } else if let Some(uid) = user_id.filter(|s| !s.is_empty()) {
            if let Some(existing) = ch.user_overwrites.iter_mut().find(|u| u.user_id == uid) {
                existing.allow = allow;
                existing.deny = deny;
            } else {
                ch.user_overwrites.push(UserOverwrite {
                    user_id: uid.to_owned(),
                    allow,
                    deny,
                });
            }
        }
        self.bump_channels_seq(&gid);
    }

    pub fn remove_channel_overwrite(
        &mut self,
        channel_id: &str,
        role_id: Option<i64>,
        user_id: Option<&str>,
    ) {
        let Some((guild_id, ch)) = self.channels.get_mut(channel_id) else {
            return;
        };
        let gid = guild_id.clone();
        ch.permission_sync = false;
        if let Some(rid) = role_id {
            ch.overwrites.retain(|o| o.role_id != rid);
        } else if let Some(uid) = user_id.filter(|s| !s.is_empty()) {
            ch.user_overwrites.retain(|u| u.user_id != uid);
        }
        self.bump_channels_seq(&gid);
    }

    pub fn set_channel_permission_sync(&mut self, channel_id: &str, permission_sync: bool) {
        let Some((guild_id, ch)) = self.channels.get_mut(channel_id) else {
            return;
        };
        let gid = guild_id.clone();
        ch.permission_sync = permission_sync;
        self.bump_channels_seq(&gid);
    }

    #[must_use]
    pub fn knows(&self, channel_id: &str) -> bool {
        self.channels.contains_key(channel_id)
    }

    #[must_use]
    pub fn guild_of(&self, channel_id: &str) -> Option<&str> {
        self.channels.get(channel_id).map(|(g, _)| g.as_str())
    }

    #[must_use]
    pub fn access_of(&self, guild_id: &str) -> Option<GuildAccess> {
        self.access.get(guild_id).cloned()
    }

    #[must_use]
    pub fn missing(&self, channel_id: &str) -> Option<Missing> {
        match self.channels.get(channel_id) {
            None => Some(Missing::Channel),
            Some((g, _)) if !self.access.contains_key(g) => Some(Missing::Access(g.clone())),
            Some(_) => None,
        }
    }

    /// # Errors
    ///
    /// 依据缺失或权限不足时返回本地错误，请求不会发出。
    pub fn check(&self, channel_id: &str, need: Need) -> AppResult<()> {
        let unknown = || AppError::Other("无法取得频道权限".into());
        let (guild, channel) = self.channels.get(channel_id).ok_or_else(unknown)?;
        let access = self.access.get(guild).ok_or_else(unknown)?;
        let me = self.me.as_deref().ok_or_else(unknown)?;
        let p = perms::channel(access, me, channel);
        if perms::has(p, need.bits()) {
            return Ok(());
        }
        let msg = if !perms::has(p, perms::VIEW) {
            "没有查看该频道的权限"
        } else if need == Need::Send {
            "没有在该频道发言的权限"
        } else {
            "没有连接该语音频道的权限"
        };
        Err(AppError::Other(msg.into()))
    }
}

fn fresher(map: &mut HashMap<String, u64>, guild_id: &str, ticket: u64) -> bool {
    let cur = map.entry(guild_id.to_owned()).or_default();
    if ticket <= *cur {
        return false;
    }
    *cur = ticket;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kook::model::{Overwrite, Role, RoleKind};
    use serde_json::json;

    fn gate(deny: u64, everyone: u64) -> Gate {
        let mut g = Gate {
            me: Some("me".into()),
            ..Gate::default()
        };
        let t = g.ticket();
        g.set_access(
            "g",
            GuildAccess {
                guild_id: "g".into(),
                owner_id: "o".into(),
                master: false,
                my_roles: vec![],
                roles: vec![Role {
                    id: 0,
                    name: String::new(),
                    color: 0,
                    position: 0,
                    hoist: false,
                    permissions: everyone,
                    kind: RoleKind::Everyone,
                    rank: i64::MIN,
                }],
                private_channels: Vec::new(),
                default_channel_id: String::new(),
                everyone_role_id: 0,
                owner_role_id: None,
                privilege_keys: Vec::new(),
                system_group_id: String::new(),
            },
            t,
        );
        let mut c = Channel::from_raw(&json!({"id": "c", "type": 2})).unwrap();
        c.overwrites = vec![Overwrite {
            role_id: 0,
            allow: 0,
            deny,
        }];
        let t = g.ticket();
        g.set_channels("g", &[c], t);
        g
    }

    const ALLP: u64 = perms::VIEW | perms::SEND | perms::VOICE_CONNECT;

    #[test]
    fn denies_without_view_or_connect() {
        assert!(gate(0, ALLP).check("c", Need::Connect).is_ok());
        assert!(gate(perms::VIEW, ALLP).check("c", Need::Connect).is_err());
        assert!(gate(perms::VIEW, ALLP).check("c", Need::Send).is_err());
        assert!(gate(perms::VIEW, ALLP).check("c", Need::Read).is_err());
        assert!(
            gate(perms::VOICE_CONNECT, ALLP)
                .check("c", Need::Connect)
                .is_err()
        );
        assert!(gate(perms::SEND, ALLP).check("c", Need::Send).is_err());
        assert!(gate(perms::SEND, ALLP).check("c", Need::Read).is_ok());
    }

    #[test]
    fn unknown_basis_is_denied() {
        let g = gate(0, ALLP);
        assert!(g.check("other", Need::Read).is_err());
        let mut g = gate(0, ALLP);
        g.me = None;
        assert!(g.check("c", Need::Read).is_err());
        let mut g = gate(0, ALLP);
        let t = g.ticket();
        g.set_channels("g", &[], t);
        assert!(!g.knows("c"));
        assert!(g.check("c", Need::Send).is_err());
    }

    #[test]
    fn late_older_result_does_not_restore_permission() {
        let mut g = gate(0, ALLP);
        let old = g.ticket();
        let new = g.ticket();
        let mut revoked = Channel::from_raw(&json!({"id": "c", "type": 2})).unwrap();
        revoked.overwrites = vec![Overwrite {
            role_id: 0,
            allow: 0,
            deny: perms::VIEW,
        }];
        g.set_channels("g", &[revoked], new);
        let stale = Channel::from_raw(&json!({"id": "c", "type": 2})).unwrap();
        g.set_channels("g", &[stale], old);
        assert!(g.check("c", Need::Connect).is_err());
    }

    #[test]
    fn missing_reports_what_to_load() {
        let mut g = Gate::default();
        assert_eq!(g.missing("c"), Some(Missing::Channel));
        let c = Channel::from_raw(&json!({"id": "c", "type": 2})).unwrap();
        let t = g.ticket();
        g.set_channels("g", &[c], t);
        assert_eq!(g.missing("c"), Some(Missing::Access("g".into())));
        assert_eq!(gate(0, ALLP).missing("c"), None);
    }

    #[test]
    fn retain_guilds_drops_left_guild() {
        let mut g = gate(0, ALLP);
        g.retain_guilds(&std::collections::HashSet::new());
        assert!(!g.knows("c"));
        assert!(g.check("c", Need::Read).is_err());
    }

    #[test]
    fn local_mutations_update_and_remove_channels_and_overwrites() {
        let mut g = gate(0, ALLP);
        let child =
            Channel::from_raw(&json!({"id": "ch2", "type": 1, "parent_id": "cat1"})).unwrap();
        let cat = Channel::from_raw(&json!({"id": "cat1", "type": 0, "is_category": 1})).unwrap();
        g.upsert_channel("g", cat, true, true);
        g.upsert_channel("g", child, true, true);
        assert!(g.check("ch2", Need::Send).is_ok());

        g.patch_channel_overwrite("ch2", Some(0), None, 0, perms::SEND);
        assert!(g.check("ch2", Need::Send).is_err());
        assert!(g.check("ch2", Need::Read).is_ok());

        g.patch_channel_overwrite("ch2", None, Some("me"), perms::SEND, 0);
        assert!(g.check("ch2", Need::Send).is_ok());

        g.remove_channel_overwrite("ch2", None, Some("me"));
        assert!(g.check("ch2", Need::Send).is_err());

        g.set_channel_overwrites("ch2", true, Vec::new(), Vec::new());
        assert!(g.check("ch2", Need::Send).is_ok());

        g.remove_channel("cat1");
        assert!(!g.knows("cat1"));
        assert!(g.knows("ch2"));
        assert_eq!(g.channels.get("ch2").unwrap().1.parent_id, None);
    }

    #[test]
    fn upsert_channel_preserves_overwrites_when_fields_omitted() {
        let mut g = gate(perms::SEND, ALLP);
        g.patch_channel_overwrite("c", None, Some("me"), perms::SEND, 0);
        assert!(g.check("c", Need::Send).is_ok());

        let partial = Channel::from_raw(&json!({"id": "c", "name": "renamed", "type": 2})).unwrap();
        g.upsert_channel("g", partial, false, false);
        let saved = &g.channels.get("c").unwrap().1;
        assert_eq!(saved.name, "renamed");
        assert_eq!(saved.overwrites.len(), 1);
        assert_eq!(saved.user_overwrites.len(), 1);
        assert!(g.check("c", Need::Send).is_ok());

        let clear_roles_only = Channel::from_raw(&json!({"id": "c", "type": 2})).unwrap();
        g.upsert_channel("g", clear_roles_only, true, false);
        let saved = &g.channels.get("c").unwrap().1;
        assert_eq!(saved.overwrites, Vec::new());
        assert_eq!(saved.user_overwrites.len(), 1);
    }

    #[test]
    fn all_local_mutations_bump_channels_seq_and_reject_stale_set_channels() {
        let mut g = gate(0, ALLP);
        let stale_list = vec![Channel::from_raw(&json!({"id": "stale", "type": 1})).unwrap()];

        let t1 = g.ticket();
        g.upsert_channel(
            "g",
            Channel::from_raw(&json!({"id": "ch1", "type": 1})).unwrap(),
            true,
            true,
        );
        g.set_channels("g", &stale_list, t1);
        assert!(g.knows("ch1") && !g.knows("stale"));

        let t2 = g.ticket();
        g.patch_channel_overwrite("ch1", Some(0), None, 0, perms::SEND);
        g.set_channels("g", &stale_list, t2);
        assert!(g.check("ch1", Need::Send).is_err() && !g.knows("stale"));

        let t3 = g.ticket();
        g.remove_channel_overwrite("ch1", Some(0), None);
        g.set_channels("g", &stale_list, t3);
        assert!(g.check("ch1", Need::Send).is_ok() && !g.knows("stale"));

        let t4 = g.ticket();
        g.set_channel_permission_sync("ch1", true);
        g.set_channels("g", &stale_list, t4);
        assert!(g.channels.get("ch1").unwrap().1.permission_sync && !g.knows("stale"));

        let t5 = g.ticket();
        g.set_channel_overwrites(
            "ch1",
            false,
            vec![Overwrite {
                role_id: 0,
                allow: 0,
                deny: perms::VIEW,
            }],
            Vec::new(),
        );
        g.set_channels("g", &stale_list, t5);
        assert!(g.check("ch1", Need::Read).is_err() && !g.knows("stale"));

        let t6 = g.ticket();
        g.remove_channel("ch1");
        g.set_channels("g", &stale_list, t6);
        assert!(!g.knows("ch1") && !g.knows("stale"));

        let fresh = g.ticket();
        g.set_channels("g", &stale_list, fresh);
        assert!(g.knows("stale"));
    }
}
