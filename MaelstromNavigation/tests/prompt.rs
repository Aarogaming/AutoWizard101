use maelstrom_navigation::{PromptDefinition, PromptRegistry};

const BUILD: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

fn prompt() -> PromptDefinition {
    PromptDefinition {
        id: "p1".into(),
        build_sha256: BUILD.into(),
        text: "Talk to Diego".into(),
    }
}

#[test]
fn matches_exact_build_gated_prompt() {
    let mut registry = PromptRegistry::default();
    assert!(registry.add(prompt()).is_ok());
    assert_eq!(
        registry.match_exact(BUILD, "Talk to Diego"),
        Some(&prompt())
    );
    assert_eq!(registry.match_exact("other", "Talk to Diego"), None);
    assert_eq!(registry.match_exact(BUILD, "talk to diego"), None);
}

#[test]
fn rejects_duplicate_and_ambiguous_prompts() {
    let mut registry = PromptRegistry::default();
    assert!(registry.add(prompt()).is_ok());
    assert_eq!(
        registry.add(prompt()),
        Err("prompt must be unique, nonblank and build-gated")
    );
    let mut ambiguous = prompt();
    ambiguous.id = "p2".into();
    assert!(registry.add(ambiguous).is_ok());
    assert_eq!(registry.match_exact(BUILD, "Talk to Diego"), None);
}
