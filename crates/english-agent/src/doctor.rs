use crate::config::{self, Config};
use crate::ollama::OllamaClient;
use crate::store::Store;
use crate::vault::Vault;
use std::path::Path;

/// Pure check: is `model` among the installed models? Ollama treats a bare name as `:latest`.
pub fn model_available(model: &str, installed: &[String]) -> bool {
    let wanted = if model.contains(':') {
        model.to_string()
    } else {
        format!("{model}:latest")
    };
    installed.iter().any(|m| *m == wanted || m == model)
}

/// Runs the checks without starting the TUI. Returns true when everything passed.
pub async fn run(cfg: &Config, cfg_path: Option<&Path>) -> bool {
    let mut ok = true;
    let mut report = |pass: bool, msg: String| {
        println!("[{}] {msg}", if pass { " ok " } else { "FAIL" });
        ok &= pass;
    };

    report(true, format!("english-agent {}", env!("CARGO_PKG_VERSION")));
    match cfg_path {
        Some(p) => report(true, format!("config: {}", p.display())),
        None => report(
            true,
            "config: built-in defaults (run `english-agent config init` to create a file)".into(),
        ),
    }

    let state = config::state_dir();
    let writable = std::fs::create_dir_all(&state).is_ok()
        && state.metadata().is_ok_and(|m| !m.permissions().readonly());
    report(
        writable,
        format!("log directory writable: {}", state.display()),
    );

    let db = cfg.database_path();
    match Store::open(&db) {
        Ok(store) => report(
            true,
            format!(
                "database ok: {} (schema v{})",
                db.display(),
                store.schema_version().unwrap_or(0)
            ),
        ),
        Err(e) => report(false, format!("database: {e:#}")),
    }

    match cfg.vault_path() {
        None => println!("[skip] memory disabled (memory.vault_path is empty)"),
        Some(p) if !p.exists() => {
            println!(
                "[skip] vault not created yet: {} (run `english-agent memory init`)",
                p.display()
            )
        }
        Some(p) => match Vault::open(&p).and_then(|v| v.check().map(|issues| (v, issues))) {
            Ok((v, issues)) if issues.is_empty() => report(
                true,
                format!(
                    "vault ok: {} ({} notes)",
                    v.root().display(),
                    v.notes().map(|n| n.len()).unwrap_or(0)
                ),
            ),
            Ok((_, issues)) => report(
                false,
                format!(
                    "vault has {} problem(s); run `english-agent memory check`",
                    issues.len()
                ),
            ),
            Err(e) => report(false, format!("vault: {e:#}")),
        },
    }

    for (pass, msg) in crate::audio_cmd::doctor_checks(cfg) {
        match pass {
            Some(p) => report(p, msg),
            None => println!("[skip] {msg}"),
        }
    }

    let client = match OllamaClient::new(&cfg.llm) {
        Ok(c) => c,
        Err(e) => {
            report(false, format!("LLM client: {e}"));
            return ok;
        }
    };
    match client.version().await {
        Ok(v) => report(
            true,
            format!("Ollama reachable at {} (version {v})", cfg.llm.base_url),
        ),
        Err(e) => {
            report(false, e.to_string());
            return ok;
        }
    }
    let installed = client.list_models().await.unwrap_or_default();
    if cfg.llm.model.is_empty() {
        report(
            false,
            format!(
                "llm.model is not set. Installed models: {}",
                installed.join(", ")
            ),
        );
    } else if model_available(&cfg.llm.model, &installed) {
        report(true, format!("model available: {}", cfg.llm.model));
    } else {
        report(
            false,
            format!(
                "model \"{}\" not installed. Installed models: {}",
                cfg.llm.model,
                installed.join(", ")
            ),
        );
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_model_name_matches_latest_tag() {
        let installed = vec!["qwen3:8b".to_string(), "gemma:latest".to_string()];
        assert!(model_available("qwen3:8b", &installed));
        assert!(model_available("gemma", &installed));
        assert!(!model_available("qwen3", &installed));
        assert!(!model_available("llama", &installed));
    }
}
