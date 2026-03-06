use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;

use super::parser;
use super::{LoadedSkill, SkillIndex, SkillMetadata};
use crate::config::{SkillsConfig, ToolAuth};
use crate::security::domain_filter::{extract_domain, is_private_or_internal};
use crate::types::SkillRef;

struct CachedSkill {
    loaded: LoadedSkill,
    fetched_at: Instant,
}

/// Validates that a URL is safe for fetching external skills.
fn validate_skill_url(url: &str) -> anyhow::Result<()> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        anyhow::bail!("Skill URL must use http:// or https:// scheme: {url}");
    }
    let domain = extract_domain(url);
    if is_private_or_internal(&domain) {
        anyhow::bail!(
            "Skill URL targets a private/internal address (SSRF blocked): {domain}"
        );
    }
    Ok(())
}

/// Resolves `SkillRef` values from RPC requests into loaded skills.
pub struct SkillResolver {
    cache: Arc<DashMap<String, CachedSkill>>,
    cache_ttl: Duration,
    client: reqwest::Client,
    registry_url: Option<String>,
    max_inline_bytes: usize,
}

impl SkillResolver {
    pub fn new(config: &SkillsConfig) -> Self {
        Self {
            cache: Arc::new(DashMap::new()),
            cache_ttl: Duration::from_secs(config.cache_ttl_secs),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            registry_url: config.registry_url.clone(),
            max_inline_bytes: config.max_inline_skill_bytes,
        }
    }

    pub async fn resolve(
        &self,
        skill_ref: &SkillRef,
        index: &mut SkillIndex,
    ) -> anyhow::Result<LoadedSkill> {
        match skill_ref {
            SkillRef::Named { name } => index
                .activate(name)?
                .ok_or_else(|| anyhow::anyhow!("Skill '{}' not found on this node", name)),
            other => self.resolve_non_named(other).await,
        }
    }

    pub async fn resolve_non_named(
        &self,
        skill_ref: &SkillRef,
    ) -> anyhow::Result<LoadedSkill> {
        match skill_ref {
            SkillRef::Inline { skill_md } => {
                if skill_md.len() > self.max_inline_bytes {
                    anyhow::bail!(
                        "Inline skill exceeds max size ({} bytes > {} limit)",
                        skill_md.len(),
                        self.max_inline_bytes
                    );
                }
                let (meta, instructions) = parser::parse_skill_md(skill_md)?;
                parser::validate_metadata(&meta)?;
                Ok(LoadedSkill {
                    metadata: meta,
                    instructions,
                })
            }
            SkillRef::Url { url, auth } => {
                validate_skill_url(url)?;
                self.resolve_url(url, auth.as_ref()).await
            }
            SkillRef::Registry {
                query,
                registry_url,
            } => {
                let base = registry_url
                    .as_deref()
                    .or(self.registry_url.as_deref())
                    .ok_or_else(|| anyhow::anyhow!("No registry URL configured"))?;
                self.resolve_registry(base, query).await
            }
            SkillRef::Named { name } => {
                anyhow::bail!("Named skill '{}' requires SkillIndex, use resolve() instead", name)
            }
        }
    }

    async fn resolve_url(
        &self,
        url: &str,
        auth: Option<&ToolAuth>,
    ) -> anyhow::Result<LoadedSkill> {
        if let Some(cached) = self.cache.get(url) {
            if cached.fetched_at.elapsed() < self.cache_ttl {
                return Ok(cached.loaded.clone());
            }
        }

        let mut req = self.client.get(url);
        match auth {
            Some(ToolAuth::Bearer { token }) => {
                req = req.bearer_auth(token);
            }
            Some(ToolAuth::Header { name, value }) => {
                req = req.header(name.as_str(), value.as_str());
            }
            Some(ToolAuth::Basic { username, password }) => {
                req = req.basic_auth(username, Some(password));
            }
            None => {}
        }

        let resp = req.send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("Failed to fetch skill from {}: {}", url, resp.status());
        }
        let content = resp.text().await?;
        let (meta, instructions) = parser::parse_skill_md(&content)?;
        parser::validate_metadata(&meta)?;

        let loaded = LoadedSkill {
            metadata: meta,
            instructions,
        };

        self.cache.insert(
            url.to_string(),
            CachedSkill {
                loaded: loaded.clone(),
                fetched_at: Instant::now(),
            },
        );

        Ok(loaded)
    }

    async fn resolve_registry(
        &self,
        base_url: &str,
        query: &str,
    ) -> anyhow::Result<LoadedSkill> {
        let cache_key = format!("registry:{}:{}", base_url, query);
        if let Some(cached) = self.cache.get(&cache_key) {
            if cached.fetched_at.elapsed() < self.cache_ttl {
                return Ok(cached.loaded.clone());
            }
        }

        validate_skill_url(base_url)?;
        let encoded_query = urlencoding::encode(query);
        let search_url = format!("{}/api/skills/search?q={}", base_url.trim_end_matches('/'), encoded_query);
        let resp = self.client.get(&search_url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("Registry search failed: {}", resp.status());
        }
        let json: serde_json::Value = resp.json().await?;

        let skill_url = json["results"][0]["skill_md_url"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("No skills found for query: {}", query))?;

        validate_skill_url(skill_url)?;
        let loaded = self.resolve_url(skill_url, None).await?;

        self.cache.insert(
            cache_key,
            CachedSkill {
                loaded: loaded.clone(),
                fetched_at: Instant::now(),
            },
        );

        Ok(loaded)
    }
}

/// Collect all skill metadata references for building the available_skills XML.
pub fn collect_skill_metadata_refs<'a>(
    node_skills: &'a [&'a SkillMetadata],
    loaded_skills: &'a [LoadedSkill],
) -> Vec<&'a SkillMetadata> {
    let mut all: Vec<&SkillMetadata> = node_skills.to_vec();
    for ls in loaded_skills {
        if !all.iter().any(|m| m.name == ls.metadata.name) {
            all.push(&ls.metadata);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SkillsConfig;
    use crate::types::SkillRef;
    use std::collections::HashMap;
    use std::fs;
    use tempfile::TempDir;

    fn valid_skill_md() -> String {
        "---\nname: test-skill\ndescription: A test skill\n---\n# Instructions\nDo the thing."
            .to_string()
    }

    fn make_metadata(name: &str) -> SkillMetadata {
        SkillMetadata {
            name: name.to_string(),
            description: format!("Description for {}", name),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        }
    }

    #[tokio::test]
    async fn resolve_inline_skill() {
        let config = SkillsConfig::default();
        let resolver = SkillResolver::new(&config);
        let skill_ref = SkillRef::Inline {
            skill_md: valid_skill_md(),
        };

        let loaded = resolver.resolve_non_named(&skill_ref).await.unwrap();
        assert_eq!(loaded.metadata.name, "test-skill");
        assert_eq!(loaded.metadata.description, "A test skill");
        assert!(loaded.instructions.contains("Do the thing."));
    }

    #[tokio::test]
    async fn resolve_inline_invalid_skill_rejected() {
        let config = SkillsConfig::default();
        let resolver = SkillResolver::new(&config);
        let skill_ref = SkillRef::Inline {
            skill_md: "# No frontmatter here\nJust plain markdown.".to_string(),
        };

        let result = resolver.resolve_non_named(&skill_ref).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn resolve_named_skill_found() {
        let tmp = TempDir::new().unwrap();
        let skill_dir = tmp.path().join("test-skill");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(skill_dir.join("SKILL.md"), valid_skill_md()).unwrap();

        let mut index = SkillIndex::scan(&[tmp.path().to_path_buf()], &HashMap::new());
        assert!(index.get("test-skill").is_some());

        let config = SkillsConfig::default();
        let resolver = SkillResolver::new(&config);
        let skill_ref = SkillRef::Named {
            name: "test-skill".to_string(),
        };

        let loaded = resolver.resolve(&skill_ref, &mut index).await.unwrap();
        assert_eq!(loaded.metadata.name, "test-skill");
        assert!(loaded.instructions.contains("Do the thing."));
    }

    #[tokio::test]
    async fn resolve_named_skill_not_found() {
        let tmp = TempDir::new().unwrap();
        let mut index = SkillIndex::scan(&[tmp.path().to_path_buf()], &HashMap::new());
        assert!(index.is_empty());

        let config = SkillsConfig::default();
        let resolver = SkillResolver::new(&config);
        let skill_ref = SkillRef::Named {
            name: "nonexistent".to_string(),
        };

        let result = resolver.resolve(&skill_ref, &mut index).await;
        assert!(result.is_err());
        assert!(
            result.unwrap_err().to_string().contains("not found"),
            "Error should mention skill not found"
        );
    }

    #[test]
    fn collect_skill_metadata_refs_merges() {
        let meta_a = make_metadata("skill-a");
        let meta_b = make_metadata("skill-b");
        let node_skills: Vec<&SkillMetadata> = vec![&meta_a];

        let loaded_b = LoadedSkill {
            metadata: meta_b.clone(),
            instructions: "Instructions for B".to_string(),
        };
        let loaded_skills = vec![loaded_b];

        let result = collect_skill_metadata_refs(&node_skills, &loaded_skills);
        assert_eq!(result.len(), 2);
        assert!(result.iter().any(|m| m.name == "skill-a"));
        assert!(result.iter().any(|m| m.name == "skill-b"));
    }

    #[test]
    fn collect_skill_metadata_refs_deduplicates() {
        let meta_a = make_metadata("skill-a");
        let meta_b = make_metadata("skill-b");
        let node_skills: Vec<&SkillMetadata> = vec![&meta_a, &meta_b];

        let loaded_a = LoadedSkill {
            metadata: make_metadata("skill-a"),
            instructions: "Duplicate A".to_string(),
        };
        let loaded_b = LoadedSkill {
            metadata: make_metadata("skill-b"),
            instructions: "Duplicate B".to_string(),
        };
        let loaded_skills = vec![loaded_a, loaded_b];

        let result = collect_skill_metadata_refs(&node_skills, &loaded_skills);
        assert_eq!(result.len(), 2);
        let names: Vec<&str> = result.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names.iter().filter(|&&n| n == "skill-a").count(),
            1,
            "skill-a should appear exactly once"
        );
        assert_eq!(
            names.iter().filter(|&&n| n == "skill-b").count(),
            1,
            "skill-b should appear exactly once"
        );
    }

    #[test]
    fn validate_skill_url_blocks_private_ips() {
        assert!(validate_skill_url("http://127.0.0.1/skill.md").is_err());
        assert!(validate_skill_url("http://10.0.0.1/skill.md").is_err());
        assert!(validate_skill_url("http://192.168.1.1/skill.md").is_err());
        assert!(validate_skill_url("http://169.254.169.254/latest").is_err());
        assert!(validate_skill_url("http://localhost/skill.md").is_err());
    }

    #[test]
    fn validate_skill_url_blocks_bad_schemes() {
        assert!(validate_skill_url("file:///etc/passwd").is_err());
        assert!(validate_skill_url("ftp://example.com/skill.md").is_err());
        assert!(validate_skill_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn validate_skill_url_allows_https() {
        assert!(validate_skill_url("https://example.com/skill.md").is_ok());
        assert!(validate_skill_url("http://example.com/skill.md").is_ok());
    }

    #[tokio::test]
    async fn resolve_inline_exceeds_size_limit() {
        let config = SkillsConfig { max_inline_skill_bytes: 50, ..Default::default() };
        let resolver = SkillResolver::new(&config);

        let big_skill = format!(
            "---\nname: big-skill\ndescription: A big skill\n---\n{}",
            "x".repeat(100)
        );
        let skill_ref = SkillRef::Inline { skill_md: big_skill };
        let result = resolver.resolve_non_named(&skill_ref).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("exceeds max size"));
    }

    #[tokio::test]
    async fn resolve_url_blocks_ssrf() {
        let config = SkillsConfig::default();
        let resolver = SkillResolver::new(&config);
        let skill_ref = SkillRef::Url {
            url: "http://169.254.169.254/latest/meta-data/".to_string(),
            auth: None,
        };
        let result = resolver.resolve_non_named(&skill_ref).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("SSRF"));
    }
}
