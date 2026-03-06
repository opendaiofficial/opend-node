use super::SkillMetadata;

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Build `<available_skills>` XML block for injection into the system prompt.
/// Contains Tier 1 metadata only (~100 tokens per skill).
pub fn build_available_skills_xml(skills: &[&SkillMetadata]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut xml = String::from("<available_skills>\n");
    for skill in skills {
        xml.push_str("  <skill>\n");
        xml.push_str(&format!("    <name>{}</name>\n", escape_xml(&skill.name)));
        xml.push_str(&format!("    <description>{}</description>\n", escape_xml(&skill.description)));
        if !skill.allowed_tools.is_empty() {
            let tools_escaped: Vec<String> = skill.allowed_tools.iter().map(|t| escape_xml(t)).collect();
            xml.push_str(&format!(
                "    <tools>{}</tools>\n",
                tools_escaped.join(", ")
            ));
        }
        xml.push_str("  </skill>\n");
    }
    xml.push_str("</available_skills>");
    xml
}

/// Build the full instructions block for activated skills (Tier 2).
pub fn build_activated_skills_instructions(
    skills: &[(SkillMetadata, String)],
) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut result = String::from("## Active Skills\n\n");
    for (meta, instructions) in skills {
        result.push_str(&format!("### Skill: {}\n\n", meta.name));
        result.push_str(instructions);
        result.push_str("\n\n");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn test_meta(name: &str, desc: &str) -> SkillMetadata {
        SkillMetadata {
            name: name.into(),
            description: desc.into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        }
    }

    #[test]
    fn empty_skills_produces_empty_xml() {
        assert_eq!(build_available_skills_xml(&[]), "");
    }

    #[test]
    fn single_skill_xml() {
        let meta = test_meta("pdf-processing", "Extract text from PDFs");
        let xml = build_available_skills_xml(&[&meta]);
        assert!(xml.contains("<available_skills>"));
        assert!(xml.contains("<name>pdf-processing</name>"));
        assert!(xml.contains("<description>Extract text from PDFs</description>"));
        assert!(xml.contains("</available_skills>"));
    }

    #[test]
    fn xml_injection_escaped() {
        let meta = test_meta("safe-skill", "A <script>alert('xss')</script> description");
        let xml = build_available_skills_xml(&[&meta]);
        assert!(!xml.contains("<script>"));
        assert!(xml.contains("&lt;script&gt;"));
        assert!(xml.contains("&lt;/script&gt;"));
    }

    #[test]
    fn multiple_skills_xml() {
        let m1 = test_meta("skill-a", "Description A");
        let m2 = test_meta("skill-b", "Description B");
        let xml = build_available_skills_xml(&[&m1, &m2]);
        assert!(xml.contains("skill-a"));
        assert!(xml.contains("skill-b"));
    }

    #[test]
    fn activated_instructions_concatenated() {
        let m1 = test_meta("skill-a", "A");
        let m2 = test_meta("skill-b", "B");
        let result = build_activated_skills_instructions(&[
            (m1, "Do step 1\nDo step 2".into()),
            (m2, "Execute action X".into()),
        ]);
        assert!(result.contains("### Skill: skill-a"));
        assert!(result.contains("Do step 1"));
        assert!(result.contains("### Skill: skill-b"));
        assert!(result.contains("Execute action X"));
    }
}
