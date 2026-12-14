//! CLI handlers for `english-agent memory ...`.

use crate::config::Config;
use crate::memory::{self, SessionData};
use crate::store::{now_unix, Store};
use crate::vault::Vault;
use anyhow::{bail, Context, Result};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn vault_path(cfg: &Config) -> Result<PathBuf> {
    cfg.vault_path()
        .context("memory.vault_path is not set; configure it or run `english-agent config init`")
}

fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub fn init(cfg: &Config, with_git: bool) -> Result<()> {
    let path = vault_path(cfg)?;
    let vault = Vault::init(&path)?;
    println!("Created vault at {}", vault.root().display());
    if with_git {
        std::fs::write(
            vault.root().join(".gitignore"),
            format!("{}/\n", crate::vault::BACKUP_DIR),
        )?;
        git(vault.root(), &["init", "-q", "-b", "main"])?;
        git(vault.root(), &["add", "-A"])?;
        git(
            vault.root(),
            &[
                "commit",
                "-q",
                "-m",
                "chore: initialize English learning vault",
            ],
        )?;
        println!("Initialized a Git repository with the first commit.");
    }
    Ok(())
}

/// Returns true when the vault has no problems.
pub fn check(cfg: &Config) -> Result<bool> {
    let vault = Vault::open(&vault_path(cfg)?)?;
    let problems = vault.check()?;
    if problems.is_empty() {
        println!("Vault OK ({} notes)", vault.notes()?.len());
    }
    for p in &problems {
        println!("[FAIL] {p}");
    }
    Ok(problems.is_empty())
}

pub fn search(cfg: &Config, query: &str) -> Result<()> {
    let vault = Vault::open(&vault_path(cfg)?)?;
    let hits = vault.search(query, 20)?;
    if hits.is_empty() {
        println!("No matches.");
    }
    for h in hits {
        println!("{}:{}: {}", h.path, h.line, h.snippet);
    }
    Ok(())
}

fn load_session(cfg: &Config, id: i64) -> Result<SessionData> {
    let store = Store::open(&cfg.database_path())?;
    let info = store
        .list_sessions()?
        .into_iter()
        .find(|s| s.id == id)
        .with_context(|| format!("session #{id} not found (see `english-agent session list`)"))?;
    let messages = store.session_messages(id)?.unwrap_or_default();
    Ok(SessionData {
        id,
        started_at: info.started_at,
        tutor: info.tutor,
        messages,
    })
}

fn print_changes(changes: &[memory::Change]) {
    for c in changes {
        println!(
            "{} {}  ({})",
            if c.is_new { "create" } else { "update" },
            c.path,
            c.description
        );
    }
}

pub fn propose(cfg: &Config, id: i64) -> Result<()> {
    let vault = Vault::open(&vault_path(cfg)?)?;
    let changes = memory::propose(&vault, &load_session(cfg, id)?)?;
    if changes.is_empty() {
        println!("Nothing to propose for session #{id}.");
        return Ok(());
    }
    print_changes(&changes);
    println!("\nApply with: english-agent memory apply {id}");
    Ok(())
}

pub fn apply(cfg: &Config, id: i64, yes: bool, commit: bool) -> Result<()> {
    let vault = Vault::open(&vault_path(cfg)?)?;
    if commit && !vault.root().join(".git").exists() {
        bail!("--commit needs a Git repository in the vault (create the vault with `memory init --git`)");
    }
    let changes = memory::propose(&vault, &load_session(cfg, id)?)?;
    if changes.is_empty() {
        println!("Nothing to apply for session #{id}.");
        return Ok(());
    }
    print_changes(&changes);
    if !yes {
        if !std::io::stdin().is_terminal() {
            bail!("approval needed: run interactively or pass --yes");
        }
        print!(
            "\nApply {} change(s) to {}? [y/N] ",
            changes.len(),
            vault.root().display()
        );
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Cancelled. Nothing was written.");
            return Ok(());
        }
    }
    let n = memory::apply(&vault, &changes, &now_unix().to_string())?;
    println!(
        "Applied {n} change(s). Previous versions of updated notes are in {}/.",
        crate::vault::BACKUP_DIR
    );
    let problems = vault.check()?;
    for p in &problems {
        println!("[warn] {p}");
    }
    if commit {
        git(vault.root(), &["add", "-A"])?;
        git(
            vault.root(),
            &["commit", "-q", "-m", &format!("memory: apply session {id}")],
        )?;
        println!("Committed to the vault repository.");
    }
    Ok(())
}
