use std::collections::{BTreeMap, BTreeSet};

use tauri::utils::acl::capability::Capability;
use tauri::utils::acl::manifest::{Manifest, PermissionFile};
use tauri::utils::acl::resolved::Resolved;
use tauri::utils::acl::{APP_ACL_KEY, ExecutionContext};
use tauri::utils::platform::Target;

fn resolve() -> Resolved {
    let permissions = [
        include_str!("../permissions/main.json"),
        include_str!("../permissions/pip.json"),
    ]
    .into_iter()
    .map(|text| serde_json::from_str::<PermissionFile>(text).unwrap())
    .collect();
    let manifest = BTreeMap::from([(APP_ACL_KEY.into(), Manifest::new(permissions, None))]);
    let capabilities = [
        include_str!("../capabilities/default.json"),
        include_str!("../capabilities/pip.json"),
    ]
    .into_iter()
    .map(|text| {
        let mut capability: Capability = serde_json::from_str(text).unwrap();
        capability
            .permissions
            .retain(|permission| permission.identifier().get_prefix().is_none());
        (capability.identifier.clone(), capability)
    })
    .collect();
    Resolved::resolve(&manifest, capabilities, Target::Windows).unwrap()
}

fn allowed(acl: &Resolved, command: &str, window: &str) -> bool {
    acl.allowed_commands.get(command).is_some_and(|entries| {
        entries.iter().any(|entry| {
            matches!(entry.context, ExecutionContext::Local)
                && entry.windows.iter().any(|pattern| pattern.matches(window))
        })
    })
}

#[test]
fn application_acl_is_enabled_for_every_registered_command() {
    let acl = resolve();
    assert!(acl.has_app_acl);
    let registered: BTreeSet<_> = include_str!("lib.rs")
        .lines()
        .filter_map(|line| line.trim().strip_prefix("commands::")?.strip_suffix(','))
        .collect();
    let allowed: BTreeSet<_> = acl.allowed_commands.keys().map(String::as_str).collect();
    assert!(!registered.is_empty());
    assert_eq!(registered, allowed);
}

#[test]
fn pip_cannot_call_account_storage_or_media_control_commands() {
    let acl = resolve();
    let pip: BTreeSet<_> = [
        "theme_preferences",
        "watch_key_frame",
        "watch_pip_current",
        "watch_pip_ratio",
        "watch_redirect",
    ]
    .into_iter()
    .collect();
    for command in acl.allowed_commands.keys() {
        assert_eq!(
            allowed(&acl, command, "pip"),
            pip.contains(command.as_str()),
            "{command}"
        );
        assert!(!allowed(&acl, command, "other"), "{command}");
        assert_eq!(
            allowed(&acl, command, "main"),
            !matches!(command.as_str(), "watch_pip_current" | "watch_pip_ratio"),
            "{command}"
        );
    }
    assert!(!allowed(&acl, "unknown_command", "main"));
}
