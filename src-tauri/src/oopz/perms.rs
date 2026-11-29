use crate::platform::types::{Channel, ChannelKind, GuildAccess};

pub const MANAGE_GROUP: &str = "MANAGE_GROUP";
pub const MANAGE_CHANNEL: &str = "MANAGE_CHANNEL";
pub const MANAGE_ROLE_MEMBER: &str = "MANAGE_ROLE_MEMBER";
pub const MOVE_VOICE: &str = "MOVE_VOICE";
pub const BLOCK_MEMBER: &str = "BLOCK_MEMBER";
pub const DISABLE_TEXT: &str = "DISABLE_TEXT";
pub const DISABLE_VOICE: &str = "DISABLE_VOICE";
pub const MOVE_MEMBER: &str = "MOVE_MEMBER";
pub const MENTION_ALL: &str = "MENTION_ALL";
pub const TOP_MESSAGE: &str = "TOP_MESSAGE";
pub const RECALL_MESSAGE: &str = "RECALL_MESSAGE";
pub const IMPORTANT_MESSAGE: &str = "IMPORTANT_MESSAGE";
pub const ORGANIZE_LOTTERY: &str = "ORGANIZE_LOTTERY";
pub const UNLIMITED_CHAT: &str = "UNLIMITED_CHAT";
pub const REMOVE_MEMBER: &str = "REMOVE_MEMBER";
pub const OPERATE_LOG_VIEW: &str = "OPERATE_LOG_VIEW";

pub const ALL_PRIVILEGE_KEYS: [&str; 16] = [
    MANAGE_GROUP,
    MANAGE_CHANNEL,
    MANAGE_ROLE_MEMBER,
    MOVE_VOICE,
    BLOCK_MEMBER,
    DISABLE_TEXT,
    DISABLE_VOICE,
    MOVE_MEMBER,
    MENTION_ALL,
    TOP_MESSAGE,
    RECALL_MESSAGE,
    IMPORTANT_MESSAGE,
    ORGANIZE_LOTTERY,
    UNLIMITED_CHAT,
    REMOVE_MEMBER,
    OPERATE_LOG_VIEW,
];

fn is_access_enabled(c: &Channel) -> bool {
    c.oopz_access
        .as_ref()
        .map_or(c.secret && !c.has_password, |oa| oa.access_enabled)
}

fn has_any_role(a: &GuildAccess, allowed: &[i64]) -> bool {
    a.my_roles.iter().any(|r| allowed.contains(r))
        || (a.everyone_role_id != 0 && allowed.contains(&a.everyone_role_id))
}

#[must_use]
pub fn has_privilege(a: &GuildAccess, key: &str) -> bool {
    a.master || a.privilege_keys.iter().any(|k| k == key)
}

#[must_use]
pub fn can_manage_groups(a: &GuildAccess) -> bool {
    has_privilege(a, MANAGE_GROUP)
}

#[must_use]
pub fn can_manage_channels(a: &GuildAccess) -> bool {
    has_privilege(a, MANAGE_CHANNEL)
}

#[must_use]
pub fn can_manage_roles_def(a: &GuildAccess) -> bool {
    a.master
}

#[must_use]
pub fn can_view_channel(a: &GuildAccess, c: &Channel) -> bool {
    if a.master || !is_access_enabled(c) {
        return true;
    }
    if c.kind == ChannelKind::Voice && c.has_password {
        return true;
    }
    a.private_channels.iter().any(|id| id == &c.id)
}

#[must_use]
pub fn can_edit_channel(a: &GuildAccess, c: &Channel) -> bool {
    can_manage_channels(a) && (!is_access_enabled(c) || can_view_channel(a, c))
}

#[must_use]
pub fn can_connect_voice_channel(_a: &GuildAccess, c: &Channel) -> bool {
    c.kind == ChannelKind::Voice
}

#[must_use]
pub fn can_send_channel(a: &GuildAccess, c: &Channel) -> bool {
    if a.master {
        return true;
    }
    if !can_view_channel(a, c) {
        return false;
    }
    if let Some(oa) = &c.oopz_access
        && oa.text_control_enabled
    {
        return has_any_role(a, &oa.text_roles);
    }
    true
}

#[must_use]
pub fn can_speak_channel(a: &GuildAccess, c: &Channel) -> bool {
    if a.master {
        return true;
    }
    if !can_view_channel(a, c) {
        return false;
    }
    if let Some(oa) = &c.oopz_access
        && oa.voice_control_enabled
    {
        return has_any_role(a, &oa.voice_roles);
    }
    true
}

#[must_use]
pub fn can_post_article(a: &GuildAccess, c: &Channel) -> bool {
    if a.master {
        return true;
    }
    if !can_view_channel(a, c) {
        return false;
    }
    if let Some(oa) = &c.oopz_access
        && oa.article_control_enabled
    {
        return has_any_role(a, &oa.article_roles);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::types::{OopzChannelAccess, Role, RoleKind};

    fn make_access(
        master: bool,
        my_roles: Vec<i64>,
        privilege_keys: &[&str],
        private_channels: &[&str],
    ) -> GuildAccess {
        GuildAccess {
            guild_id: "area-1".into(),
            owner_id: String::new(),
            master,
            my_roles,
            roles: vec![
                Role {
                    id: 100,
                    name: "域主".into(),
                    color: 0,
                    position: 99_999,
                    hoist: true,
                    permissions: 0,
                    kind: RoleKind::Owner,
                    rank: 99_999,
                },
                Role {
                    id: 101,
                    name: "高级管理员".into(),
                    color: 0,
                    position: 99,
                    hoist: true,
                    permissions: 0,
                    kind: RoleKind::Custom,
                    rank: 99,
                },
                Role {
                    id: 102,
                    name: "全体成员".into(),
                    color: 0,
                    position: 1,
                    hoist: false,
                    permissions: 0,
                    kind: RoleKind::Everyone,
                    rank: 1,
                },
            ],
            private_channels: private_channels.iter().map(|s| (*s).to_owned()).collect(),
            default_channel_id: String::new(),
            everyone_role_id: 102,
            owner_role_id: Some(100),
            privilege_keys: privilege_keys.iter().map(|s| (*s).to_owned()).collect(),
            system_group_id: "sys-1".into(),
        }
    }

    fn make_channel(
        id: &str,
        kind: ChannelKind,
        has_password: bool,
        oopz_access: OopzChannelAccess,
    ) -> Channel {
        Channel {
            id: id.into(),
            name: id.into(),
            kind,
            raw_type: match kind {
                ChannelKind::Text => 1,
                ChannelKind::Voice => 2,
                _ => 0,
            },
            parent_id: None,
            level: 0,
            limit: 0,
            overwrites: Vec::new(),
            user_overwrites: Vec::new(),
            has_password,
            permission_sync: false,
            users: Vec::new(),
            preview: String::new(),
            secret: oopz_access.access_enabled || has_password,
            home: false,
            temp: false,
            raw_kind: if kind == ChannelKind::Article {
                "ARTICLE".into()
            } else {
                String::new()
            },
            topic: String::new(),
            slow_mode: 0,
            slow_mode_reply: 0,
            voice_quality: String::new(),
            default_layout: 0,
            sort_order: 0,
            is_private: false,
            oopz_access: Some(oopz_access),
        }
    }

    #[test]
    fn high_admin_with_all_16_keys_cannot_bypass_private_roles_or_role_crud() {
        let admin = make_access(false, vec![101, 102], &ALL_PRIVILEGE_KEYS, &[]);
        assert!(can_manage_groups(&admin));
        assert!(can_manage_channels(&admin));
        assert!(!can_manage_roles_def(&admin));
        for key in ALL_PRIVILEGE_KEYS {
            assert!(has_privilege(&admin, key));
        }

        let private_text = make_channel(
            "ch-priv-text",
            ChannelKind::Text,
            false,
            OopzChannelAccess {
                access_enabled: true,
                text_control_enabled: true,
                text_roles: vec![100],
                ..OopzChannelAccess::default()
            },
        );
        assert!(!can_view_channel(&admin, &private_text));
        assert!(!can_edit_channel(&admin, &private_text));
        assert!(!can_send_channel(&admin, &private_text));

        let public_text_restricted = make_channel(
            "ch-pub-text",
            ChannelKind::Text,
            false,
            OopzChannelAccess {
                text_control_enabled: true,
                text_roles: vec![100],
                ..OopzChannelAccess::default()
            },
        );
        assert!(can_view_channel(&admin, &public_text_restricted));
        assert!(can_edit_channel(&admin, &public_text_restricted));
        assert!(!can_send_channel(&admin, &public_text_restricted));

        let voice_restricted = make_channel(
            "ch-voice",
            ChannelKind::Voice,
            false,
            OopzChannelAccess {
                voice_control_enabled: true,
                voice_roles: vec![100],
                ..OopzChannelAccess::default()
            },
        );
        assert!(!can_speak_channel(&admin, &voice_restricted));

        let article_restricted = make_channel(
            "ch-art",
            ChannelKind::Article,
            false,
            OopzChannelAccess {
                article_control_enabled: true,
                article_roles: vec![100],
                ..OopzChannelAccess::default()
            },
        );
        assert!(!can_post_article(&admin, &article_restricted));
    }

    #[test]
    fn owner_bypasses_all_controls_and_can_manage_roles() {
        let owner = make_access(true, vec![100, 102], &[], &[]);
        assert!(can_manage_groups(&owner));
        assert!(can_manage_channels(&owner));
        assert!(can_manage_roles_def(&owner));
        assert!(has_privilege(&owner, OPERATE_LOG_VIEW));

        let locked = make_channel(
            "ch-locked",
            ChannelKind::Article,
            false,
            OopzChannelAccess {
                access_enabled: true,
                text_control_enabled: true,
                voice_control_enabled: true,
                article_control_enabled: true,
                ..OopzChannelAccess::default()
            },
        );
        assert!(can_view_channel(&owner, &locked));
        assert!(can_edit_channel(&owner, &locked));
        assert!(can_send_channel(&owner, &locked));
        assert!(can_speak_channel(&owner, &locked));
        assert!(can_post_article(&owner, &locked));
    }

    #[test]
    fn voice_password_bypasses_private_access_and_a7x_edit_gate_follows_view() {
        let admin = make_access(false, vec![101, 102], &[MANAGE_CHANNEL], &["ch-granted"]);
        let pw_voice = make_channel(
            "ch-pw-voice",
            ChannelKind::Voice,
            true,
            OopzChannelAccess {
                access_enabled: true,
                ..OopzChannelAccess::default()
            },
        );
        assert!(can_view_channel(&admin, &pw_voice));
        assert!(can_edit_channel(&admin, &pw_voice));
        assert!(can_speak_channel(&admin, &pw_voice));

        let pw_text = make_channel(
            "ch-pw-text",
            ChannelKind::Text,
            true,
            OopzChannelAccess {
                access_enabled: true,
                ..OopzChannelAccess::default()
            },
        );
        assert!(!can_view_channel(&admin, &pw_text));
        assert!(!can_edit_channel(&admin, &pw_text));

        let granted_private = make_channel(
            "ch-granted",
            ChannelKind::Article,
            false,
            OopzChannelAccess {
                access_enabled: true,
                article_control_enabled: true,
                article_roles: vec![101],
                ..OopzChannelAccess::default()
            },
        );
        assert!(can_view_channel(&admin, &granted_private));
        assert!(can_edit_channel(&admin, &granted_private));
        assert!(can_post_article(&admin, &granted_private));

        let member = make_access(false, vec![102], &[], &["ch-granted"]);
        assert!(can_view_channel(&member, &granted_private));
        assert!(!can_edit_channel(&member, &granted_private));
        assert!(!can_post_article(&member, &granted_private));
    }

    #[test]
    fn voice_connect_follows_ajq_allowing_server_resolution_while_keeping_view_and_edit() {
        let member = make_access(false, vec![102], &[], &[]);
        let admin = make_access(false, vec![101, 102], &[MANAGE_CHANNEL], &[]);

        let private_voice = make_channel(
            "ch-priv-voice",
            ChannelKind::Voice,
            false,
            OopzChannelAccess {
                access_enabled: true,
                ..OopzChannelAccess::default()
            },
        );
        assert!(!can_view_channel(&member, &private_voice));
        assert!(!can_view_channel(&admin, &private_voice));
        assert!(!can_edit_channel(&admin, &private_voice));
        assert!(can_connect_voice_channel(&member, &private_voice));
        assert!(can_connect_voice_channel(&admin, &private_voice));

        let pw_voice = make_channel(
            "ch-pw-voice",
            ChannelKind::Voice,
            true,
            OopzChannelAccess::default(),
        );
        assert!(can_connect_voice_channel(&member, &pw_voice));

        let text = make_channel(
            "ch-text",
            ChannelKind::Text,
            false,
            OopzChannelAccess::default(),
        );
        let article = make_channel(
            "ch-art",
            ChannelKind::Article,
            false,
            OopzChannelAccess::default(),
        );
        assert!(!can_connect_voice_channel(&member, &text));
        assert!(!can_connect_voice_channel(&member, &article));
    }
}
