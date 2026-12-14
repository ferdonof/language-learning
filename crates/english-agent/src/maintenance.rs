//! Backups and retention: SQLite snapshots, vault backup pruning and log rotation.

use crate::store::format_utc;
use crate::vault::{Vault, BACKUP_DIR};
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// Consistent snapshot of the database (`VACUUM INTO`, safe while the app is running).
pub fn backup_db(db: &Path, dest_dir: &Path, now: i64) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("cannot create {}", dest_dir.display()))?;
    let stamp = format_utc(now).replace([' ', ':'], "").replace('-', "");
    let dest = dest_dir.join(format!("english-agent-{stamp}-{now}.sqlite3"));
    let conn = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("cannot open database {}", db.display()))?;
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])
        .with_context(|| format!("cannot write backup {}", dest.display()))?;
    Ok(dest)
}

/// Deletes all but the newest `keep` snapshots (names sort chronologically). Returns how many were removed.
pub fn prune_db_backups(dir: &Path, keep: usize) -> Result<usize> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name().is_some_and(|n| {
                    n.to_string_lossy().starts_with("english-agent-")
                        && n.to_string_lossy().ends_with(".sqlite3")
                })
            })
            .collect(),
        Err(_) => return Ok(0),
    };
    files.sort();
    let surplus = files.len().saturating_sub(keep);
    for f in files.iter().take(surplus) {
        std::fs::remove_file(f).with_context(|| format!("cannot remove {}", f.display()))?;
    }
    Ok(surplus)
}

/// Keeps the newest `keep` backup folders the app made inside the vault (named by unix time).
pub fn prune_vault_backups(vault: &Vault, keep: usize) -> Result<usize> {
    let root = vault.root().join(BACKUP_DIR);
    let mut stamps: Vec<(i64, PathBuf)> = match std::fs::read_dir(&root) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                e.file_name()
                    .to_string_lossy()
                    .parse::<i64>()
                    .ok()
                    .map(|n| (n, e.path()))
            })
            .collect(),
        Err(_) => return Ok(0),
    };
    stamps.sort();
    let surplus = stamps.len().saturating_sub(keep);
    for (_, p) in stamps.iter().take(surplus) {
        std::fs::remove_dir_all(p).with_context(|| format!("cannot remove {}", p.display()))?;
    }
    Ok(surplus)
}

/// Removes rotated log files (`english-agent.log.YYYY-MM-DD`) older than `keep_days`.
pub fn prune_logs(dir: &Path, keep_days: i64, now: i64) -> usize {
    let cutoff = format_utc(now - keep_days * 86_400)[..10].to_string();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for e in rd.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(date) = name.strip_prefix("english-agent.log.") {
            if date.len() == 10 && date < cutoff.as_str() && std::fs::remove_file(e.path()).is_ok()
            {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use domain::{ChatMessage, Role, TutorMode};

    #[test]
    fn db_backup_is_a_consistent_openable_copy() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("live.sqlite3");
        let mut store = Store::open(&db).unwrap();
        let id = store.create_session(TutorMode::Writing, 1).unwrap();
        store
            .add_messages(
                id,
                TutorMode::Writing,
                &[ChatMessage::new(Role::User, "kept")],
                1,
            )
            .unwrap();
        let backup = backup_db(&db, &dir.path().join("backups"), 1_796_342_400).unwrap();
        assert!(backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("english-agent-20261204"));
        let copy = Store::open(&backup).unwrap();
        assert_eq!(
            copy.session_messages(id).unwrap().unwrap()[0].content,
            "kept"
        );
        assert!(backup_db(
            &dir.path().join("missing.sqlite3"),
            &dir.path().join("b2"),
            1
        )
        .is_err());
    }

    #[test]
    fn prune_keeps_newest_snapshots_only_and_ignores_other_files() {
        let dir = tempfile::tempdir().unwrap();
        for n in 1..=5 {
            std::fs::write(
                dir.path()
                    .join(format!("english-agent-2026120{n}-{n}.sqlite3")),
                "x",
            )
            .unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "keep me").unwrap();
        assert_eq!(prune_db_backups(dir.path(), 2).unwrap(), 3);
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "english-agent-20261204-4.sqlite3",
                "english-agent-20261205-5.sqlite3",
                "notes.txt"
            ]
        );
        assert_eq!(prune_db_backups(&dir.path().join("nope"), 2).unwrap(), 0);
    }

    #[test]
    fn vault_backup_pruning_keeps_newest_stamps_numerically() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::init(&dir.path().join("v")).unwrap();
        for stamp in ["9", "10", "100"] {
            v.write_atomic(&format!("{BACKUP_DIR}/{stamp}/a.md"), "x")
                .unwrap();
        }
        assert_eq!(prune_vault_backups(&v, 1).unwrap(), 2);
        assert!(v.exists(&format!("{BACKUP_DIR}/100/a.md")));
        assert!(
            !v.exists(&format!("{BACKUP_DIR}/9/a.md"))
                && !v.exists(&format!("{BACKUP_DIR}/10/a.md"))
        );
        assert!(
            v.exists("01-Learner-Profile/Profile.md"),
            "notes are never touched"
        );
    }

    #[test]
    fn old_logs_are_removed_by_date_and_recent_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_796_342_400; // 2026-12-04
        for d in ["2026-11-01", "2026-11-19", "2026-11-20", "2026-12-04"] {
            std::fs::write(dir.path().join(format!("english-agent.log.{d}")), "x").unwrap();
        }
        std::fs::write(dir.path().join("other.log.2020-01-01"), "x").unwrap();
        assert_eq!(prune_logs(dir.path(), 14, now), 2);
        assert!(dir.path().join("english-agent.log.2026-11-20").exists());
        assert!(!dir.path().join("english-agent.log.2026-11-19").exists());
        assert!(dir.path().join("other.log.2020-01-01").exists());
    }
}
