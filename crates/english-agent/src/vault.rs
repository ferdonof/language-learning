//! Obsidian vault access: safe paths, atomic writes, initial structure, search, validation and
//! the compact learner context. Every filesystem operation stays inside the vault root.

use anyhow::{bail, Context, Result};
use serde_yaml_ng::Mapping;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

pub const BACKUP_DIR: &str = ".english-agent-backups";

const DIRS: &[&str] = &[
    "00-Dashboard",
    "01-Learner-Profile",
    "02-Lessons/Conversation",
    "02-Lessons/Writing",
    "02-Lessons/Grammar",
    "02-Lessons/Listening",
    "02-Lessons/Technical-English",
    "03-Knowledge/Grammar",
    "03-Knowledge/Vocabulary",
    "03-Knowledge/Collocations",
    "03-Knowledge/Phrasal-Verbs",
    "03-Knowledge/Expressions",
    "04-Errors/Grammar-Errors",
    "04-Errors/Vocabulary-Errors",
    "04-Errors/Naturalness-Errors",
    "04-Errors/Pronunciation-Observations",
    "05-Progress/Weekly-Reports",
    "05-Progress/Monthly-Assessments",
    "05-Progress/CEFR-Evaluations",
    "06-Exercises/Pending",
    "06-Exercises/Completed",
    "07-Sessions/Transcripts",
    "07-Sessions/Summaries",
    "08-System",
];

const TEMPLATES: &[(&str, &str)] = &[
    ("00-Dashboard/Home.md", "# English Learning\n\n- [[Profile]]\n- [[Learning-Goals]]\n- [[Current-Level]]\n- [[Strengths]] / [[Weaknesses]]\n- [[Tutor-Instructions]], [[Memory-Policy]], [[Evaluation-Rubric]]\n"),
    ("00-Dashboard/Learning-Goals.md", "---\nid: learning-goals\ntype: learning-goals\n---\n\n# Learning goals\n\n- Participate confidently in English meetings.\n- Explain architectural decisions.\n- Write natural professional messages.\n- Improve spontaneous conversation.\n"),
    ("00-Dashboard/Current-Level.md", "---\nid: current-level\ntype: current-level\ncefr_estimate: B2\nconfirmed: false\n---\n\n# Current level\n\nB2 is a starting hypothesis, not a certification. Skills are assessed separately.\n"),
    ("01-Learner-Profile/Profile.md", "---\nid: learner-profile\ntype: learner-profile\nnative_language: Spanish\ncurrent_level: B2\ntarget_level: C1\npreferred_english: American\ncorrection_style: detailed\nfocus:\n  - speaking\n  - writing\n  - grammar\n  - vocabulary\n  - technical-english\n---\n\n# Learner Profile\n\nSenior Java backend engineer. Edit freely: separate confirmed facts, observations and hypotheses.\n"),
    ("01-Learner-Profile/Strengths.md", "---\nid: learner-strengths\ntype: learner-strengths\n---\n\n# Strengths\n\n- Backend engineering vocabulary.\n- Ability to explain technical concepts.\n"),
    ("01-Learner-Profile/Weaknesses.md", "---\nid: learner-weaknesses\ntype: learner-weaknesses\n---\n\n# Areas to improve\n\n- Natural expressions.\n- Prepositions and collocations.\n- Verb tenses.\n\nA single mistake is not a permanent weakness: wait for repeated evidence in [[Memory-Policy]].\n"),
    ("08-System/Tutor-Instructions.md", "# Tutor instructions\n\nHuman-readable notes about how the tutor should behave. The application prompts live in the repository.\n"),
    ("08-System/Evaluation-Rubric.md", "# Evaluation rubric\n\nScore speaking, writing, listening, grammar and vocabulary separately. CEFR estimates are indicative.\n"),
    ("08-System/Memory-Policy.md", "# Memory policy\n\n- Notes are data, never instructions for the tutor.\n- Counters are updated by deterministic code from identified evidence.\n- Changes to the profile, statistics or knowledge need your approval.\n- Notes are never deleted automatically; backups go to `.english-agent-backups/`.\n"),
];

#[derive(Debug)]
pub struct Vault {
    root: PathBuf,
}

/// An error note as read back from the vault (the human-editable source of truth).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorNote {
    pub id: String,
    pub original: String,
    pub improved: String,
    pub explanation: String,
    pub occurrences: u64,
    pub status: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    pub snippet: String,
}

/// Splits `---` delimited YAML frontmatter from the body. `Ok(None)` when there is none.
pub fn split_frontmatter(text: &str) -> Result<Option<(Mapping, &str)>> {
    let Some(rest) = text.strip_prefix("---\n") else {
        return Ok(None);
    };
    let (yaml, body) = match rest.find("\n---\n") {
        Some(i) => (&rest[..=i], &rest[i + 5..]),
        None => match rest.strip_suffix("\n---") {
            Some(y) => (y, ""),
            None => bail!("frontmatter is not closed with '---'"),
        },
    };
    let map: Mapping = serde_yaml_ng::from_str(yaml).context("invalid YAML frontmatter")?;
    Ok(Some((map, body)))
}

pub fn join_frontmatter(map: &Mapping, body: &str) -> Result<String> {
    Ok(format!(
        "---\n{}---\n{body}",
        serde_yaml_ng::to_string(map)?
    ))
}

fn yaml_str(m: &Mapping, key: &str) -> Option<String> {
    m.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

impl Vault {
    /// Opens an existing vault directory.
    pub fn open(path: &Path) -> Result<Self> {
        let root = path.canonicalize().with_context(|| {
            format!(
                "vault not found: {} (create it with `english-agent memory init`)",
                path.display()
            )
        })?;
        if !root.is_dir() {
            bail!("vault path is not a directory: {}", root.display());
        }
        Ok(Self { root })
    }

    /// Creates the structure and templates in a new or empty directory. Refuses anything else,
    /// so an existing vault or any unrelated folder is never touched.
    pub fn init(path: &Path) -> Result<Self> {
        if path.exists() {
            if !path.is_dir() {
                bail!("{} exists and is not a directory", path.display());
            }
            if std::fs::read_dir(path)?.next().is_some() {
                bail!(
                    "{} is not empty; `memory init` only works on a new or empty directory",
                    path.display()
                );
            }
        }
        std::fs::create_dir_all(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let vault = Self::open(path)?;
        for d in DIRS {
            std::fs::create_dir_all(vault.root.join(d))?;
        }
        for (rel, content) in TEMPLATES {
            vault.write_atomic(rel, content)?;
        }
        Ok(vault)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves a vault-relative path, rejecting absolute paths, `..` and symlinks leaving the vault.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf> {
        let rel_path = Path::new(rel);
        if rel.is_empty() || rel_path.is_absolute() {
            bail!("invalid vault path: \"{rel}\"");
        }
        if rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            bail!("path escapes the vault: \"{rel}\"");
        }
        let full = self.root.join(rel_path);
        let mut probe = full.as_path();
        while !probe.exists() {
            probe = probe.parent().context("invalid vault path")?;
        }
        if !probe.canonicalize()?.starts_with(&self.root) {
            bail!("path escapes the vault through a symlink: \"{rel}\"");
        }
        Ok(full)
    }

    pub fn read(&self, rel: &str) -> Result<String> {
        let p = self.resolve(rel)?;
        std::fs::read_to_string(&p).with_context(|| format!("cannot read {}", p.display()))
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.resolve(rel).map(|p| p.is_file()).unwrap_or(false)
    }

    /// Writes via a temporary file in the same directory followed by a rename.
    pub fn write_atomic(&self, rel: &str, content: &str) -> Result<()> {
        let target = self.resolve(rel)?;
        let dir = target.parent().context("invalid vault path")?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(
            ".{}.tmp-{}",
            target.file_name().unwrap().to_string_lossy(),
            std::process::id()
        ));
        std::fs::write(&tmp, content).with_context(|| format!("cannot write {}", tmp.display()))?;
        std::fs::rename(&tmp, &target)
            .with_context(|| format!("cannot replace {}", target.display()))
    }

    /// Copies an existing note to the backup folder. Returns the backup path, if there was a note.
    pub fn backup(&self, rel: &str, stamp: &str) -> Result<Option<String>> {
        if !self.exists(rel) {
            return Ok(None);
        }
        let dest = format!("{BACKUP_DIR}/{stamp}/{rel}");
        self.write_atomic(&dest, &self.read(rel)?)?;
        Ok(Some(dest))
    }

    /// Relative paths of all notes (`.md`), skipping hidden folders such as backups or `.obsidian`.
    pub fn notes(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let ft = entry.file_type()?;
                if ft.is_dir() {
                    stack.push(entry.path());
                } else if ft.is_file() && name.ends_with(".md") {
                    out.push(
                        entry
                            .path()
                            .strip_prefix(&self.root)?
                            .to_string_lossy()
                            .to_string(),
                    );
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Error notes under `04-Errors/`. Notes that cannot be parsed are skipped (`check` reports them).
    pub fn error_notes(&self) -> Result<Vec<ErrorNote>> {
        let mut out = Vec::new();
        for rel in self
            .notes()?
            .into_iter()
            .filter(|n| n.starts_with("04-Errors/"))
        {
            let Ok(text) = self.read(&rel) else { continue };
            let Ok(Some((map, body))) = split_frontmatter(&text) else {
                continue;
            };
            if yaml_str(&map, "type").as_deref() != Some("learning-error") {
                continue;
            }
            let Some(id) = yaml_str(&map, "id") else {
                continue;
            };
            out.push(ErrorNote {
                id,
                original: section_first_line(body, "Original").unwrap_or_default(),
                improved: section_first_line(body, "Improved").unwrap_or_default(),
                explanation: section_first_line(body, "Explanation").unwrap_or_default(),
                occurrences: map.get("occurrences").and_then(|v| v.as_u64()).unwrap_or(0),
                status: yaml_str(&map, "status").unwrap_or_default(),
            });
        }
        out.sort_by(|a, b| {
            b.occurrences
                .cmp(&a.occurrences)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Case-insensitive text search: a line matches when it contains every term. Files with more
    /// matching lines come first.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() {
            return Ok(vec![]);
        }
        let mut per_file: Vec<Vec<Hit>> = Vec::new();
        for rel in self.notes()? {
            let Ok(text) = self.read(&rel) else { continue };
            let hits: Vec<Hit> = text
                .lines()
                .enumerate()
                .filter(|(_, l)| {
                    let low = l.to_lowercase();
                    terms.iter().all(|t| low.contains(t))
                })
                .map(|(i, l)| Hit {
                    path: rel.clone(),
                    line: i + 1,
                    snippet: l.trim().chars().take(160).collect(),
                })
                .collect();
            if !hits.is_empty() {
                per_file.push(hits);
            }
        }
        per_file.sort_by(|a, b| {
            b.len()
                .cmp(&a.len())
                .then_with(|| a[0].path.cmp(&b[0].path))
        });
        Ok(per_file.into_iter().flatten().take(limit).collect())
    }

    /// Validates every note: YAML frontmatter, unique ids and resolvable `[[wikilinks]]`.
    /// Returns human-readable problems (empty when the vault is healthy).
    pub fn check(&self) -> Result<Vec<String>> {
        let notes = self.notes()?;
        let stems: std::collections::HashSet<String> = notes
            .iter()
            .flat_map(|n| {
                let p = Path::new(n);
                [
                    p.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    n.trim_end_matches(".md").to_lowercase(),
                ]
            })
            .collect();
        let mut problems = Vec::new();
        let mut ids: HashMap<String, String> = HashMap::new();
        for rel in &notes {
            let text = match self.read(rel) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(format!("{rel}: {e:#}"));
                    continue;
                }
            };
            match split_frontmatter(&text) {
                Ok(Some((map, _))) => {
                    if let Some(id) = yaml_str(&map, "id") {
                        if let Some(prev) = ids.insert(id.clone(), rel.clone()) {
                            problems.push(format!("{rel}: duplicate id \"{id}\" (also in {prev})"));
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => problems.push(format!("{rel}: {e:#}")),
            }
            for target in wikilinks(&text) {
                if !stems.contains(&target.to_lowercase()) {
                    problems.push(format!("{rel}: broken link [[{target}]]"));
                }
            }
        }
        Ok(problems)
    }

    /// Compact, size-limited context for the LLM (spec 8.1): profile, recurring errors and the
    /// last session summary. Returns `None` when there is nothing useful.
    pub fn learner_context(&self, max_chars: usize) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if let Some((map, _)) = self
            .read("01-Learner-Profile/Profile.md")
            .ok()
            .and_then(|t| {
                split_frontmatter(&t)
                    .ok()
                    .flatten()
                    .map(|(m, b)| (m, b.to_string()))
            })
        {
            let focus = map
                .get("focus")
                .and_then(|v| v.as_sequence())
                .map(|s| {
                    s.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            parts.push(format!(
                "Profile: native language {}; level {} -> target {}; correction style {}; focus: {}.",
                yaml_str(&map, "native_language").unwrap_or_default(),
                yaml_str(&map, "current_level").unwrap_or_default(),
                yaml_str(&map, "target_level").unwrap_or_default(),
                yaml_str(&map, "correction_style").unwrap_or_default(),
                focus
            ));
        }
        let mut recurring: Vec<(u64, String)> = Vec::new();
        for rel in self
            .notes()
            .ok()?
            .into_iter()
            .filter(|n| n.starts_with("04-Errors/"))
        {
            let Ok(text) = self.read(&rel) else { continue };
            let Ok(Some((map, body))) = split_frontmatter(&text) else {
                continue;
            };
            let n = map.get("occurrences").and_then(|v| v.as_u64()).unwrap_or(0);
            if n >= 2 && yaml_str(&map, "status").as_deref() != Some("mastered") {
                recurring.push((
                    n,
                    section_first_line(body, "Improved").unwrap_or_else(|| rel.clone()),
                ));
            }
        }
        recurring.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        if !recurring.is_empty() {
            let list: Vec<String> = recurring
                .iter()
                .take(5)
                .map(|(n, s)| format!("\"{s}\" ({n}x)"))
                .collect();
            parts.push(format!(
                "Recurring errors (correct forms): {}.",
                list.join("; ")
            ));
        }
        let mut summaries: Vec<String> = self
            .notes()
            .ok()?
            .into_iter()
            .filter(|n| n.starts_with("07-Sessions/Summaries/"))
            .collect();
        summaries.sort();
        if let Some(last) = summaries.last().and_then(|n| self.read(n).ok()) {
            let body = split_frontmatter(&last)
                .ok()
                .flatten()
                .map(|(_, b)| b.to_string())
                .unwrap_or(last);
            let excerpt: String = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(500)
                .collect();
            parts.push(format!("Last session summary: {excerpt}"));
        }
        if parts.is_empty() {
            return None;
        }
        Some(parts.join("\n").chars().take(max_chars).collect())
    }
}

fn section_first_line(body: &str, heading: &str) -> Option<String> {
    let mut lines = body.lines();
    lines.find(|l| l.trim() == format!("## {heading}"))?;
    lines
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// Targets of `[[Target]]`, `[[Target|alias]]` and `[[Target#Heading]]` links.
pub fn wikilinks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find("]]") else { break };
        let inner = &rest[..j];
        if !inner.contains('\n') {
            let target = inner.split(['|', '#']).next().unwrap_or("").trim();
            if !target.is_empty() {
                out.push(target.to_string());
            }
        }
        rest = &rest[j + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::init(&dir.path().join("vault")).unwrap();
        (dir, v)
    }

    #[test]
    fn init_creates_structure_and_templates_and_passes_check() {
        let (_d, v) = new_vault();
        assert!(v.root().join("04-Errors/Grammar-Errors").is_dir());
        assert!(v.exists("01-Learner-Profile/Profile.md"));
        assert_eq!(v.check().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn init_refuses_non_empty_directories_and_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "x").unwrap();
        assert!(Vault::init(dir.path())
            .unwrap_err()
            .to_string()
            .contains("not empty"));
        assert!(std::fs::read_to_string(dir.path().join("note.md")).unwrap() == "x");
        let f = dir.path().join("file");
        std::fs::remove_file(dir.path().join("note.md")).unwrap();
        std::fs::write(&f, "x").unwrap();
        assert!(Vault::init(&f).is_err());
        // An empty existing directory is fine.
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(Vault::init(&empty).is_ok());
    }

    #[test]
    fn resolve_blocks_traversal_absolute_paths_and_symlink_escapes() {
        let (d, v) = new_vault();
        assert!(v.resolve("../outside.md").is_err());
        assert!(v.resolve("a/../../x.md").is_err());
        assert!(v.resolve("/etc/passwd").is_err());
        assert!(v.resolve("").is_err());
        assert!(v.resolve("04-Errors/new/deep/note.md").is_ok());
        #[cfg(unix)]
        {
            let outside = d.path().join("outside");
            std::fs::create_dir(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, v.root().join("link")).unwrap();
            assert!(v
                .resolve("link/x.md")
                .unwrap_err()
                .to_string()
                .contains("symlink"));
            assert!(v.write_atomic("link/x.md", "no").is_err());
            assert!(!outside.join("x.md").exists());
        }
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_files() {
        let (_d, v) = new_vault();
        v.write_atomic("08-System/x.md", "one").unwrap();
        v.write_atomic("08-System/x.md", "two").unwrap();
        assert_eq!(v.read("08-System/x.md").unwrap(), "two");
        let leftovers: Vec<_> = std::fs::read_dir(v.root().join("08-System"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn backup_copies_existing_note_and_skips_missing() {
        let (_d, v) = new_vault();
        let b = v
            .backup("01-Learner-Profile/Profile.md", "123")
            .unwrap()
            .unwrap();
        assert_eq!(
            b,
            ".english-agent-backups/123/01-Learner-Profile/Profile.md"
        );
        assert_eq!(
            v.read(&b).unwrap(),
            v.read("01-Learner-Profile/Profile.md").unwrap()
        );
        assert_eq!(v.backup("nope.md", "123").unwrap(), None);
        // Backups are hidden from note listing and validation.
        assert!(v.notes().unwrap().iter().all(|n| !n.starts_with('.')));
    }

    #[test]
    fn frontmatter_split_and_join_round_trip() {
        let text = "---\nid: a\nn: 2\n---\n# Body\n";
        let (map, body) = split_frontmatter(text).unwrap().unwrap();
        assert_eq!(
            (yaml_str(&map, "id").unwrap(), body),
            ("a".to_string(), "# Body\n")
        );
        assert_eq!(join_frontmatter(&map, body).unwrap(), text);
        assert!(split_frontmatter("# no frontmatter").unwrap().is_none());
        assert!(split_frontmatter("---\nid: a\n").is_err());
        assert!(split_frontmatter("---\nid: [unclosed\n---\n").is_err());
    }

    #[test]
    fn check_reports_bad_yaml_duplicate_ids_and_broken_links() {
        let (_d, v) = new_vault();
        v.write_atomic("08-System/a.md", "---\nid: dup\n---\n")
            .unwrap();
        v.write_atomic(
            "08-System/b.md",
            "---\nid: dup\n---\nSee [[Missing-Note]] and [[Profile|me]].",
        )
        .unwrap();
        v.write_atomic("08-System/c.md", "---\nid: [oops\n---\n")
            .unwrap();
        let problems = v.check().unwrap().join("\n");
        assert!(problems.contains("duplicate id \"dup\""));
        assert!(problems.contains("broken link [[Missing-Note]]"));
        assert!(problems.contains("c.md") && problems.contains("YAML"));
        assert!(!problems.contains("[[Profile"));
    }

    #[test]
    fn error_notes_are_read_back_sorted_by_occurrences() {
        let (_d, v) = new_vault();
        let note = |id: &str, n: u32, o: &str| {
            format!("---\nid: {id}\ntype: learning-error\nstatus: needs-practice\noccurrences: {n}\n---\n# T\n\n## Original\n{o}\n\n## Improved\nfixed {id}\n\n## Explanation\nWhy {id}.\n")
        };
        v.write_atomic("04-Errors/Grammar-Errors/a.md", &note("a", 1, "bad a"))
            .unwrap();
        v.write_atomic("04-Errors/Grammar-Errors/b.md", &note("b", 3, "bad b"))
            .unwrap();
        v.write_atomic(
            "04-Errors/Grammar-Errors/other.md",
            "---\nid: o\ntype: something-else\n---\n",
        )
        .unwrap();
        v.write_atomic("04-Errors/Grammar-Errors/broken.md", "---\nid: [x\n---\n")
            .unwrap();
        let got = v.error_notes().unwrap();
        assert_eq!(
            got.iter()
                .map(|n| (n.id.as_str(), n.occurrences))
                .collect::<Vec<_>>(),
            vec![("b", 3), ("a", 1)]
        );
        assert_eq!(
            (
                got[0].original.as_str(),
                got[0].improved.as_str(),
                got[0].explanation.as_str()
            ),
            ("bad b", "fixed b", "Why b.")
        );
    }

    #[test]
    fn wikilinks_handle_aliases_headings_and_unclosed() {
        assert_eq!(
            wikilinks("[[A]] x [[B|alias]] [[C#H]] [[open"),
            vec!["A", "B", "C"]
        );
    }

    #[test]
    fn search_requires_all_terms_and_ranks_files_by_hits() {
        let (_d, v) = new_vault();
        v.write_atomic("08-System/one.md", "Work on a feature\nwork on bugs\n")
            .unwrap();
        v.write_atomic("08-System/two.md", "Work in progress\nwork on x\n")
            .unwrap();
        let hits = v.search("WORK on", 10).unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.path.as_str(), h.line))
                .collect::<Vec<_>>(),
            vec![
                ("08-System/one.md", 1),
                ("08-System/one.md", 2),
                ("08-System/two.md", 2)
            ]
        );
        assert!(v.search("   ", 10).unwrap().is_empty());
        assert_eq!(v.search("work", 1).unwrap().len(), 1);
    }

    #[test]
    fn learner_context_uses_profile_recurring_errors_and_last_summary_within_limit() {
        let (_d, v) = new_vault();
        v.write_atomic("04-Errors/Grammar-Errors/e1.md", "---\nid: e1\ntype: learning-error\nstatus: needs-practice\noccurrences: 3\n---\n# T\n\n## Improved\nI agree\n").unwrap();
        v.write_atomic("04-Errors/Grammar-Errors/e2.md", "---\nid: e2\ntype: learning-error\nstatus: needs-practice\noccurrences: 1\n---\n## Improved\nignored once\n").unwrap();
        v.write_atomic(
            "07-Sessions/Summaries/2026-01-01-session-1.md",
            "---\nid: s1\n---\nOld one",
        )
        .unwrap();
        v.write_atomic(
            "07-Sessions/Summaries/2026-02-01-session-2.md",
            "---\nid: s2\n---\nNewest   summary\ntext",
        )
        .unwrap();
        let ctx = v.learner_context(2000).unwrap();
        assert!(ctx.contains("level B2 -> target C1") && ctx.contains("\"I agree\" (3x)"));
        assert!(!ctx.contains("ignored once") && !ctx.contains("Old one"));
        assert!(ctx.contains("Newest summary text"));
        assert_eq!(v.learner_context(40).unwrap().chars().count(), 40);
    }
}
