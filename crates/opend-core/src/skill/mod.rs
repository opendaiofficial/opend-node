pub mod parser;
pub mod prompt;
pub mod resolver;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::SkillEntryConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillMetadata {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    pub compatibility: Option<String>,
    #[serde(default)]
    pub metadata: HashMap<String, String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SkillEntry {
    pub metadata: SkillMetadata,
    pub path: PathBuf,
    pub instructions: Option<String>,
    pub config: SkillEntryConfig,
}

#[derive(Debug, Clone)]
pub struct LoadedSkill {
    pub metadata: SkillMetadata,
    pub instructions: String,
}

/// Index of all skills discovered at startup from configured directories.
/// Skills are identified by name; higher-precedence directories win on conflict.
pub struct SkillIndex {
    entries: HashMap<String, SkillEntry>,
}

impl SkillIndex {
    /// Scan directories for skill definitions. Each subdirectory containing
    /// a `SKILL.md` file is treated as a skill. Directories are scanned in
    /// order; the first directory to define a given skill name wins.
    pub fn scan(dirs: &[PathBuf], entry_configs: &HashMap<String, SkillEntryConfig>) -> Self {
        let mut entries = HashMap::new();
        for dir in dirs {
            if !dir.exists() {
                continue;
            }
            let read_dir = match std::fs::read_dir(dir) {
                Ok(rd) => rd,
                Err(e) => {
                    tracing::warn!(dir = %dir.display(), error = %e, "Cannot read skills directory");
                    continue;
                }
            };
            for entry in read_dir.flatten() {
                let skill_dir = entry.path();
                if !skill_dir.is_dir() {
                    continue;
                }
                let skill_md_path = skill_dir.join("SKILL.md");
                if !skill_md_path.exists() {
                    continue;
                }
                match load_skill_metadata(&skill_md_path) {
                    Ok((meta, _)) => {
                        let dir_name = skill_dir
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("");
                        if dir_name != meta.name {
                            tracing::warn!(
                                dir_name,
                                skill_name = %meta.name,
                                "Skill directory name does not match SKILL.md name, skipping"
                            );
                            continue;
                        }
                        if entries.contains_key(&meta.name) {
                            tracing::debug!(name = %meta.name, dir = %dir.display(), "Skill already loaded from higher-precedence dir, skipping");
                            continue;
                        }
                        let is_disabled = entry_configs
                            .get(&meta.name)
                            .and_then(|c| c.enabled)
                            .map(|e| !e)
                            .unwrap_or(false);
                        if is_disabled {
                            tracing::debug!(name = %meta.name, "Skill disabled by config");
                            continue;
                        }
                        let config = entry_configs
                            .get(&meta.name)
                            .cloned()
                            .unwrap_or_default();
                        entries.insert(
                            meta.name.clone(),
                            SkillEntry {
                                metadata: meta,
                                path: skill_md_path,
                                instructions: None,
                                config,
                            },
                        );
                    }
                    Err(e) => {
                        tracing::warn!(path = %skill_md_path.display(), error = %e, "Failed to parse SKILL.md");
                    }
                }
            }
        }
        tracing::info!(count = entries.len(), "Skills index loaded");
        Self { entries }
    }

    pub fn list(&self) -> Vec<&SkillMetadata> {
        self.entries.values().map(|e| &e.metadata).collect()
    }

    pub fn get(&self, name: &str) -> Option<&SkillEntry> {
        self.entries.get(name)
    }

    /// Activate a skill by loading its full instructions (Tier 2).
    pub fn activate(&mut self, name: &str) -> anyhow::Result<Option<LoadedSkill>> {
        let entry = match self.entries.get_mut(name) {
            Some(e) => e,
            None => return Ok(None),
        };
        if entry.instructions.is_none() {
            let content = std::fs::read_to_string(&entry.path)?;
            let (_, instructions) = parser::parse_skill_md(&content)?;
            entry.instructions = Some(instructions);
        }
        Ok(Some(LoadedSkill {
            metadata: entry.metadata.clone(),
            instructions: entry.instructions.clone().unwrap_or_default(),
        }))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn load_skill_metadata(path: &Path) -> anyhow::Result<(SkillMetadata, String)> {
    let content = std::fs::read_to_string(path)?;
    let (meta, instructions) = parser::parse_skill_md(&content)?;
    parser::validate_metadata(&meta)?;
    Ok((meta, instructions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn create_skill_dir(parent: &Path, name: &str, content: &str) {
        let dir = parent.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), content).unwrap();
    }

    #[test]
    fn scan_discovers_skills() {
        let tmp = TempDir::new().unwrap();
        create_skill_dir(
            tmp.path(),
            "pdf-processing",
            "---\nname: pdf-processing\ndescription: Extract text from PDFs\n---\n# Steps\n1. Download\n2. Extract",
        );
        create_skill_dir(
            tmp.path(),
            "code-review",
            "---\nname: code-review\ndescription: Review code quality\n---\n# Review steps",
        );

        let index = SkillIndex::scan(&[tmp.path().to_path_buf()], &HashMap::new());
        assert_eq!(index.len(), 2);
        assert!(index.get("pdf-processing").is_some());
        assert!(index.get("code-review").is_some());
    }

    #[test]
    fn higher_precedence_dir_wins() {
        let tmp1 = TempDir::new().unwrap();
        let tmp2 = TempDir::new().unwrap();
        create_skill_dir(
            tmp1.path(),
            "my-skill",
            "---\nname: my-skill\ndescription: From dir 1\n---\nInstructions 1",
        );
        create_skill_dir(
            tmp2.path(),
            "my-skill",
            "---\nname: my-skill\ndescription: From dir 2\n---\nInstructions 2",
        );

        let index = SkillIndex::scan(
            &[tmp1.path().to_path_buf(), tmp2.path().to_path_buf()],
            &HashMap::new(),
        );
        assert_eq!(index.len(), 1);
        assert_eq!(index.get("my-skill").unwrap().metadata.description, "From dir 1");
    }

    #[test]
    fn disabled_skill_skipped() {
        let tmp = TempDir::new().unwrap();
        create_skill_dir(
            tmp.path(),
            "disabled-skill",
            "---\nname: disabled-skill\ndescription: Should be skipped\n---\nContent",
        );

        let mut entries = HashMap::new();
        entries.insert(
            "disabled-skill".to_string(),
            SkillEntryConfig {
                enabled: Some(false),
            },
        );

        let index = SkillIndex::scan(&[tmp.path().to_path_buf()], &entries);
        assert_eq!(index.len(), 0);
    }

    #[test]
    fn activate_loads_instructions() {
        let tmp = TempDir::new().unwrap();
        create_skill_dir(
            tmp.path(),
            "my-skill",
            "---\nname: my-skill\ndescription: Test skill\n---\n# Detailed Instructions\nDo this then that.",
        );

        let mut index = SkillIndex::scan(&[tmp.path().to_path_buf()], &HashMap::new());
        assert!(index.get("my-skill").unwrap().instructions.is_none());

        let loaded = index.activate("my-skill").unwrap().unwrap();
        assert!(loaded.instructions.contains("Detailed Instructions"));
    }

    #[test]
    fn dir_name_mismatch_skipped() {
        let tmp = TempDir::new().unwrap();
        create_skill_dir(
            tmp.path(),
            "wrong-dir-name",
            "---\nname: actual-skill-name\ndescription: Mismatched\n---\nContent",
        );

        let index = SkillIndex::scan(&[tmp.path().to_path_buf()], &HashMap::new());
        assert_eq!(index.len(), 0);
        assert!(index.get("actual-skill-name").is_none());
    }
}
