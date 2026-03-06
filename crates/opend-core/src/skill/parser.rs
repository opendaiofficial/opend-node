use std::collections::HashMap;

use super::SkillMetadata;

/// Parse a SKILL.md file into metadata (from YAML frontmatter) and instructions
/// (Markdown body after the closing `---`).
pub fn parse_skill_md(content: &str) -> anyhow::Result<(SkillMetadata, String)> {
    let trimmed = content.trim();
    if !trimmed.starts_with("---") {
        anyhow::bail!("SKILL.md must start with YAML frontmatter (---)");
    }

    let after_first = &trimmed[3..];
    let end_idx = after_first
        .find("\n---")
        .ok_or_else(|| anyhow::anyhow!("SKILL.md missing closing --- for frontmatter"))?;

    let yaml_str = &after_first[..end_idx];
    let body_start = end_idx + 4; // skip \n---
    let instructions = if body_start < after_first.len() {
        after_first[body_start..].trim().to_string()
    } else {
        String::new()
    };

    let raw: RawFrontmatter = serde_yaml::from_str(yaml_str)
        .map_err(|e| anyhow::anyhow!("Invalid YAML frontmatter: {}", e))?;

    let allowed_tools = match raw.allowed_tools {
        Some(AllowedToolsValue::String(s)) => {
            s.split_whitespace().map(|t| t.to_string()).collect()
        }
        Some(AllowedToolsValue::Array(v)) => v,
        None => Vec::new(),
    };

    let metadata = SkillMetadata {
        name: raw.name.unwrap_or_default(),
        description: raw.description.unwrap_or_default(),
        license: raw.license,
        compatibility: raw.compatibility,
        metadata: raw.metadata.unwrap_or_default(),
        allowed_tools,
    };

    Ok((metadata, instructions))
}

/// Supports both space-delimited string (Anthropic spec) and YAML array.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AllowedToolsValue {
    String(String),
    Array(Vec<String>),
}

#[derive(serde::Deserialize)]
struct RawFrontmatter {
    name: Option<String>,
    description: Option<String>,
    license: Option<String>,
    compatibility: Option<String>,
    metadata: Option<HashMap<String, String>>,
    #[serde(rename = "allowed-tools")]
    allowed_tools: Option<AllowedToolsValue>,
}

/// Validate a skill's metadata fields.
pub fn validate_metadata(meta: &SkillMetadata) -> anyhow::Result<()> {
    use std::sync::LazyLock;

    static NAME_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[a-z0-9]([a-z0-9-]*[a-z0-9])?$").unwrap());

    if meta.name.is_empty() || meta.name.len() > 64 {
        anyhow::bail!(
            "Skill name must be 1-64 characters, got {} chars",
            meta.name.len()
        );
    }
    if !NAME_RE.is_match(&meta.name) {
        anyhow::bail!(
            "Skill name must match [a-z0-9-], no leading/trailing/consecutive hyphens: '{}'",
            meta.name
        );
    }
    if meta.name.contains("--") {
        anyhow::bail!("Skill name must not contain consecutive hyphens: '{}'", meta.name);
    }
    if meta.description.is_empty() || meta.description.len() > 1024 {
        anyhow::bail!(
            "Skill description must be 1-1024 characters, got {} chars",
            meta.description.len()
        );
    }
    if let Some(ref compat) = meta.compatibility {
        if compat.len() > 500 {
            anyhow::bail!(
                "Skill compatibility must be max 500 characters, got {} chars",
                compat.len()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_skill_md() {
        let content = r#"---
name: pdf-processing
description: Extract text and tables from PDF files
license: MIT
allowed-tools:
  - file_read
  - http_fetch
---
# Steps
1. Download the PDF
2. Extract text using OCR
3. Return structured data"#;

        let (meta, instructions) = parse_skill_md(content).unwrap();
        assert_eq!(meta.name, "pdf-processing");
        assert_eq!(meta.description, "Extract text and tables from PDF files");
        assert_eq!(meta.license.as_deref(), Some("MIT"));
        assert_eq!(meta.allowed_tools, vec!["file_read", "http_fetch"]);
        assert!(instructions.contains("Download the PDF"));
    }

    #[test]
    fn parse_missing_frontmatter() {
        let content = "# Just markdown\nNo frontmatter here.";
        assert!(parse_skill_md(content).is_err());
    }

    #[test]
    fn parse_missing_closing_delimiter() {
        let content = "---\nname: test\ndescription: test\nNo closing delimiter";
        assert!(parse_skill_md(content).is_err());
    }

    #[test]
    fn validate_valid_name() {
        let meta = SkillMetadata {
            name: "pdf-processing".into(),
            description: "A valid skill".into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_ok());
    }

    #[test]
    fn validate_empty_name() {
        let meta = SkillMetadata {
            name: "".into(),
            description: "A valid description".into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_err());
    }

    #[test]
    fn validate_invalid_name_chars() {
        let meta = SkillMetadata {
            name: "PDF_Processing".into(),
            description: "A valid description".into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_err());
    }

    #[test]
    fn validate_consecutive_hyphens() {
        let meta = SkillMetadata {
            name: "bad--name".into(),
            description: "A valid description".into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_err());
    }

    #[test]
    fn validate_description_too_long() {
        let meta = SkillMetadata {
            name: "valid-name".into(),
            description: "x".repeat(1025),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_err());
    }

    #[test]
    fn parse_allowed_tools_space_delimited() {
        let content = "---\nname: my-skill\ndescription: A test\nallowed-tools: \"Bash(git:*) Read Write\"\n---\nInstructions";
        let (meta, _) = parse_skill_md(content).unwrap();
        assert_eq!(meta.allowed_tools, vec!["Bash(git:*)", "Read", "Write"]);
    }

    #[test]
    fn validate_compatibility_too_long() {
        let meta = SkillMetadata {
            name: "valid-name".into(),
            description: "Valid description".into(),
            license: None,
            compatibility: Some("x".repeat(501)),
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_err());
    }

    #[test]
    fn validate_compatibility_within_limit() {
        let meta = SkillMetadata {
            name: "valid-name".into(),
            description: "Valid description".into(),
            license: None,
            compatibility: Some("x".repeat(500)),
            metadata: HashMap::new(),
            allowed_tools: vec![],
        };
        assert!(validate_metadata(&meta).is_ok());
    }
}
