//! Exact-match, build-gated arrival prompt vocabulary. Caller supplies every prompt.

#[derive(Debug, Clone, PartialEq)]
pub struct PromptDefinition {
    pub id: String,
    pub build_sha256: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PromptRegistry {
    entries: Vec<PromptDefinition>,
}

impl PromptRegistry {
    pub fn add(&mut self, entry: PromptDefinition) -> Result<(), &'static str> {
        if entry.id.trim().is_empty()
            || entry.build_sha256.trim().is_empty()
            || entry.text.trim().is_empty()
            || self.entries.iter().any(|existing| existing.id == entry.id)
        {
            return Err("prompt must be unique, nonblank and build-gated");
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Exact match only; ambiguity and unknown builds stay unknown.
    pub fn match_exact(&self, build: &str, text: &str) -> Option<&PromptDefinition> {
        if build.trim().is_empty() || text.trim().is_empty() {
            return None;
        }
        let mut found = self
            .entries
            .iter()
            .filter(|entry| entry.build_sha256 == build && entry.text == text);
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
}
