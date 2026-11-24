use std::path::Path;

use serde_json::{Value, json};

use super::*;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cdapp-storage-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::canonicalize(d).unwrap()
}

#[test]
fn default_root_is_created_and_legacy_files_move() {
    let base = temp("default");
    let fixed = base.join("fixed");
    let legacy = base.join("legacy");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("audio.json"), b"{}").unwrap();
    fs::write(legacy.join("saying.json"), b"[]").unwrap();
    fs::write(legacy.join(LEGACY_CREDENTIALS), b"c").unwrap();
    let s = open(&fixed, &base.join("data"), &legacy);
    let migrated = credentials_path_for(&fixed, crate::platform::Platform::Kook);
    assert_eq!(s.status, Status::Ready);
    assert!(s.root.join(MARKER).is_file());
    assert!(s.root.join("config/audio.json").is_file());
    assert!(s.root.join("cache/saying.json").is_file());
    assert_eq!(fs::read(&migrated).unwrap(), b"c");
    assert!(!legacy.join("audio.json").exists());
    assert!(!legacy.join(LEGACY_CREDENTIALS).exists());
    drop(s);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn fixed_legacy_credentials_migrate_to_kook_and_keep_existing_target() {
    let base = temp("fixed-legacy-creds");
    let fixed = base.join("fixed");
    let legacy = base.join("legacy");
    fs::create_dir_all(&fixed).unwrap();
    fs::create_dir_all(&legacy).unwrap();
    fs::write(fixed.join(LEGACY_CREDENTIALS), b"from-fixed").unwrap();
    fs::write(legacy.join(LEGACY_CREDENTIALS), b"from-legacy").unwrap();
    let s = open(&fixed, &base.join("data"), &legacy);
    let kook = credentials_path_for(&fixed, crate::platform::Platform::Kook);
    assert_eq!(fs::read(&kook).unwrap(), b"from-fixed");
    assert!(!fixed.join(LEGACY_CREDENTIALS).exists());
    assert!(!legacy.join(LEGACY_CREDENTIALS).exists());
    drop(s);

    let oopz = credentials_path_for(&fixed, crate::platform::Platform::Oopz);
    assert_ne!(kook, oopz);
    assert!(kook.ends_with(Path::new("credentials/kook.json")));
    assert!(oopz.ends_with(Path::new("credentials/oopz.json")));

    fs::remove_dir_all(base).unwrap();
}

#[test]
fn missing_custom_root_is_not_created() {
    let base = temp("missing");
    let fixed = base.join("fixed");
    let gone = base.join("gone");
    write_location(&fixed, Some(&gone)).unwrap();
    let s = open(&fixed, &base.join("data"), &base);
    assert_eq!(s.status, Status::Missing);
    assert!(!gone.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn second_instance_is_locked() {
    let base = temp("lock");
    let a = open(&base.join("fixed"), &base.join("data"), &base);
    let b = open(&base.join("fixed"), &base.join("data"), &base);
    assert_eq!(a.status, Status::Ready);
    assert_eq!(b.status, Status::Locked);
    drop((a, b));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn copy_root_skips_lock_and_verifies() {
    let base = temp("copy");
    let from = base.join("from");
    fs::create_dir_all(from.join("cache/a")).unwrap();
    fs::create_dir_all(from.join(CREDENTIALS_DIR)).unwrap();
    fs::write(from.join("cache/a/x"), b"123").unwrap();
    fs::write(from.join(LOCK), b"").unwrap();
    fs::write(from.join(LEGACY_CREDENTIALS), b"c").unwrap();
    fs::write(from.join(CREDENTIALS_DIR).join("kook.json"), b"k").unwrap();
    fs::write(from.join(CREDENTIALS_DIR).join("oopz.json"), b"o").unwrap();
    fs::write(from.join(LOCATION), b"{}").unwrap();
    write_marker(&from).unwrap();
    let to = base.join("to");
    copy_root(&from, &to).unwrap();
    assert_eq!(fs::read(to.join("cache/a/x")).unwrap(), b"123");
    assert!(to.join(MARKER).is_file());
    assert!(!to.join(LOCK).exists());
    assert!(!to.join(LEGACY_CREDENTIALS).exists());
    assert!(!to.join(CREDENTIALS_DIR).exists());
    assert!(!to.join(LOCATION).exists());
    remove_root(&from).unwrap();
    assert!(from.join(LEGACY_CREDENTIALS).is_file());
    assert!(from.join(CREDENTIALS_DIR).join("kook.json").is_file());
    assert!(from.join(CREDENTIALS_DIR).join("oopz.json").is_file());
    assert!(!from.join("cache").exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn installs_empty_root_into_new_or_existing_empty_target() {
    let base = temp("install-empty");
    let from = base.join("from");
    write_marker(&from).unwrap();
    for name in ["new", "existing"] {
        let to = base.join(name);
        if name == "existing" {
            fs::create_dir(&to).unwrap();
        }
        install_root(&from, &to).unwrap();
        assert!(to.join(MARKER).is_file());
    }
    assert!(from.join(MARKER).is_file());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn failed_copy_preserves_source_and_existing_target_contents() {
    let base = temp("failed-install");
    let from = base.join("from");
    fs::create_dir_all(from.join("accounts/me")).unwrap();
    let source = from.join("accounts/me/state.json");
    fs::write(&source, b"saved").unwrap();
    let to = base.join("to");
    fs::create_dir(&to).unwrap();
    assert!(install_root(&from, &to).is_err());
    assert_eq!(fs::read(&source).unwrap(), b"saved");
    assert!(to.is_dir());
    assert!(fs::read_dir(&to).unwrap().next().is_none());
    fs::write(to.join("user.txt"), b"keep").unwrap();
    assert!(install_root(&from, &to).is_err());
    assert_eq!(fs::read(to.join("user.txt")).unwrap(), b"keep");
    assert_eq!(fs::read(&source).unwrap(), b"saved");
    assert!(fs::read_dir(&base).unwrap().all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".cdapp-migrate-")
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn enumeration_failure_does_not_install_a_root() {
    let base = temp("enumeration-error");
    let from = base.join("missing");
    let to = base.join("to");
    assert!(files(&from).is_err());
    assert!(install_root(&from, &to).is_err());
    assert!(!to.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn json_is_versioned_and_remove_is_idempotent() {
    let bytes = json_bytes(&json!({ "value": 4, "v": 0 })).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({ "v": 1, "value": 4 })
    );
    assert!(json_bytes(&Vec::<u8>::new()).is_err());
    let base = temp("remove");
    let file = base.join("saved.json");
    write_raw(&file, &bytes, false).unwrap();
    remove_raw(&file).unwrap();
    remove_raw(&file).unwrap();
    assert!(!file.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn target_must_not_nest() {
    let base = temp("nest");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    assert!(checked_target(&root, &root).is_err());
    assert!(checked_target(&root, &root.join("sub")).is_err());
    assert!(checked_target(&root, &base).is_err());
    assert!(checked_target(&root, Path::new("rel")).is_err());
    assert_eq!(
        checked_target(&root, &base.join("new")).unwrap(),
        base.join("new")
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn move_file_and_fallback_write_atomically_with_private_flag() {
    let base = temp("move-private");
    let src = base.join("src.json");
    let dst = base.join("nested").join("dst.json");
    fs::write(&src, br#"{"token":"secret"}"#).unwrap();
    move_file(&src, &dst, true);
    assert!(!src.exists());
    assert_eq!(fs::read(&dst).unwrap(), br#"{"token":"secret"}"#);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&dst).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let src2 = base.join("src2.json");
    let dst2 = base.join("nested").join("dst2.json");
    fs::write(&src2, br#"{"token":"secret-2"}"#).unwrap();
    copy_move_fallback(&src2, &dst2, true).unwrap();
    assert!(!src2.exists());
    assert!(!dst2.with_extension("tmp").exists());
    assert_eq!(fs::read(&dst2).unwrap(), br#"{"token":"secret-2"}"#);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&dst2).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let src3 = base.join("src3.json");
    let dst3 = base.join("dst3.json");
    fs::write(&src3, b"public").unwrap();
    move_file(&src3, &dst3, false);
    assert!(!src3.exists());
    assert_eq!(fs::read(&dst3).unwrap(), b"public");

    fs::remove_dir_all(base).unwrap();
}
