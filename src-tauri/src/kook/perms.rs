use super::model::{Channel, GuildAccess};

pub const ADMIN: u64 = 1 << 0;
pub const MANAGE_CHANNELS: u64 = 1 << 5;
pub const KICK: u64 = 1 << 6;
pub const BAN: u64 = 1 << 7;
pub const MANAGE_ROLES: u64 = 1 << 10;
pub const VIEW: u64 = 1 << 11;
pub const SEND: u64 = 1 << 12;
pub const MANAGE_MESSAGES: u64 = 1 << 13;
pub const UPLOAD: u64 = 1 << 14;
pub const VOICE_CONNECT: u64 = 1 << 15;
pub const VOICE_MANAGE: u64 = 1 << 16;
pub const MENTION_ALL: u64 = 1 << 17;
pub const REACT: u64 = 1 << 18;
pub const FREE_MIC: u64 = 1 << 22;
pub const SPEAK: u64 = 1 << 23;
pub const SERVER_DEAFEN: u64 = 1 << 24;
pub const SERVER_MUTE: u64 = 1 << 25;
pub const PLAY_MUSIC: u64 = 1 << 27;
pub const GOLIVE: u64 = 1 << 28;
pub const REPLY_POST: u64 = 1 << 29;
pub const VOICE_RECORD: u64 = 1 << 30;
pub const LAUNCH_TEAM: u64 = 1 << 31;
pub const MINI_GAME: u64 = 1 << 32;

pub const ALL: u64 = u64::MAX;

#[must_use]
pub fn base(a: &GuildAccess) -> u64 {
    if a.master {
        return ALL;
    }
    let of = |id: i64| {
        a.roles
            .iter()
            .find(|r| r.id == id)
            .map_or(0, |r| r.permissions)
    };
    let p = a.my_roles.iter().fold(of(0), |p, id| p | of(*id));
    if p & ADMIN == 0 { p } else { ALL }
}

#[must_use]
pub fn channel(a: &GuildAccess, me: &str, c: &Channel) -> u64 {
    let mut p = base(a);
    if p == ALL {
        return ALL;
    }
    let apply = |p: u64, allow: u64, deny: u64| (p & !deny) | allow;
    for o in c.overwrites.iter().filter(|o| o.role_id == 0) {
        p = apply(p, o.allow, o.deny);
    }
    let (allow, deny) = c
        .overwrites
        .iter()
        .filter(|o| o.role_id != 0 && a.my_roles.contains(&o.role_id))
        .fold((0, 0), |(al, de), o| (al | o.allow, de | o.deny));
    p = apply(p, allow, deny);
    for u in c.user_overwrites.iter().filter(|u| u.user_id == me) {
        p = apply(p, u.allow, u.deny);
    }
    p
}

#[must_use]
pub fn has(p: u64, bits: u64) -> bool {
    p & bits == bits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kook::model::{Overwrite, Role, RoleKind, UserOverwrite};

    fn access(everyone: u64, mine: &[(i64, u64)], master: bool) -> GuildAccess {
        let mut roles = vec![role(0, everyone)];
        roles.extend(mine.iter().map(|(id, p)| role(*id, *p)));
        GuildAccess {
            guild_id: "g".into(),
            owner_id: "o".into(),
            master,
            my_roles: mine.iter().map(|(id, _)| *id).collect(),
            roles,
            private_channels: Vec::new(),
            default_channel_id: String::new(),
            everyone_role_id: 0,
            owner_role_id: None,
            privilege_keys: Vec::new(),
            system_group_id: String::new(),
        }
    }

    fn role(id: i64, permissions: u64) -> Role {
        Role {
            id,
            name: String::new(),
            color: 0,
            position: 0,
            hoist: false,
            permissions,
            kind: if id == 0 {
                RoleKind::Everyone
            } else {
                RoleKind::Custom
            },
            rank: if id == 0 { i64::MIN } else { 0 },
        }
    }

    fn chan(ow: &[(i64, u64, u64)], uow: &[(&str, u64, u64)]) -> Channel {
        let v = serde_json::json!({"id": "c", "type": 1});
        let mut c = Channel::from_raw(&v).unwrap();
        c.overwrites = ow
            .iter()
            .map(|&(role_id, allow, deny)| Overwrite {
                role_id,
                allow,
                deny,
            })
            .collect();
        c.user_overwrites = uow
            .iter()
            .map(|&(u, allow, deny)| UserOverwrite {
                user_id: u.into(),
                allow,
                deny,
            })
            .collect();
        c
    }

    #[test]
    fn overwrite_order_matches_server() {
        let a = access(VIEW | SEND, &[(5, 0)], false);
        let p = channel(&a, "me", &chan(&[(0, 0, SEND), (5, SEND, 0)], &[]));
        assert!(has(p, VIEW | SEND));
        let p = channel(&a, "me", &chan(&[(5, 0, SEND)], &[("me", SEND, 0)]));
        assert!(has(p, SEND));
        let p = channel(&a, "me", &chan(&[(5, SEND, 0)], &[("me", 0, SEND)]));
        assert!(!has(p, SEND));
        let p = channel(&a, "me", &chan(&[(9, 0, VIEW)], &[("x", 0, VIEW)]));
        assert!(has(p, VIEW));
    }

    #[test]
    fn user_allow_overrides_everyone_deny() {
        let a = access(VIEW, &[], false);
        let c = chan(&[(0, 0, VIEW)], &[("me", VIEW, 0)]);
        assert!(has(channel(&a, "me", &c), VIEW));
        assert!(!has(channel(&a, "other", &c), VIEW));
    }

    #[test]
    fn master_and_admin_bypass() {
        let c = chan(&[(0, 0, VIEW | VOICE_CONNECT)], &[]);
        assert_eq!(channel(&access(0, &[], true), "me", &c), ALL);
        assert_eq!(channel(&access(0, &[(3, ADMIN)], false), "me", &c), ALL);
        assert!(!has(channel(&access(VIEW, &[], false), "me", &c), VIEW));
    }

    #[test]
    fn high_64bit_permissions_multi_role_allow_beats_deny_and_user_beats_role() {
        let high = GOLIVE | REPLY_POST | VOICE_RECORD | LAUNCH_TEAM | MINI_GAME;
        assert!(MINI_GAME > u64::from(u32::MAX));
        let a = access(VIEW, &[(10, REPLY_POST), (20, MINI_GAME)], false);
        let c = chan(
            &[
                (0, 0, REPLY_POST | MINI_GAME),
                (10, 0, REPLY_POST | GOLIVE | LAUNCH_TEAM),
                (20, REPLY_POST | GOLIVE | VOICE_RECORD | MINI_GAME, 0),
            ],
            &[],
        );
        let p = channel(&a, "me", &c);
        assert!(has(
            p,
            VIEW | GOLIVE | REPLY_POST | VOICE_RECORD | MINI_GAME
        ));
        assert!(!has(p, LAUNCH_TEAM));

        let c_user_deny = chan(
            &[(20, high, 0)],
            &[("me", LAUNCH_TEAM, MINI_GAME | REPLY_POST)],
        );
        let p_user = channel(&a, "me", &c_user_deny);
        assert!(has(p_user, GOLIVE | VOICE_RECORD | LAUNCH_TEAM));
        assert!(!has(p_user, REPLY_POST));
        assert!(!has(p_user, MINI_GAME));
    }
}
