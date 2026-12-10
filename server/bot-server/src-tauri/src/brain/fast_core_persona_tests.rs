use super::*;

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let home = std::env::var("HOME").expect("HOME");
        let dir = PathBuf::from(home).join("Xiaodai_Server/runtime/tmp/persona-tests").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Dir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn fast(dir: &Dir) -> FastCore {
    FastCore::new(&FastCoreConfig::default(), &HarnessConfig::default(), &dir.0).unwrap()
}

#[test]
fn set_persona_swaps_the_prefix_and_keeps_routes_and_suffix() {
    let dir = Dir::new();
    let fast = fast(&dir);
    let before = fast.core().config().clone();
    let old = super::super::persona::core();
    let ids = |c: &xd::Config| c.routes.iter().map(|r| r.id.clone()).collect::<Vec<_>>();

    assert!(fast.set_persona("新的人设"));
    let after = fast.core().config().clone();
    assert!(after.system_prompt.starts_with("新的人设"));
    assert!(after.codex.instructions.starts_with("新的人设"));
    assert_eq!(after.system_prompt.strip_prefix("新的人设"), before.system_prompt.strip_prefix(old.as_str()));
    assert_eq!(after.codex.instructions.strip_prefix("新的人设"), before.codex.instructions.strip_prefix(old.as_str()));
    assert!(after.system_prompt.contains(ESCALATE_MARK));
    assert_eq!(ids(&before), ids(&after));
    assert!(!fast.set_persona("新的人设"), "same text is a no-op");
}

#[tokio::test]
async fn apply_persona_reports_change_once() {
    let dir = Dir::new();
    let fast = fast(&dir);
    assert!(fast.apply_persona("另一个人设").await);
    assert!(!fast.apply_persona("另一个人设").await);
    assert!(fast.core().config().system_prompt.starts_with("另一个人设"));
}

#[test]
fn core_config_prompts_start_with_the_persona_so_hot_swap_applies() {
    // set_persona swaps a prefix; both the HTTP prompt and Luna's instructions
    // (which append the emotion rule and the Luna tool rules) must start with it.
    let dir = Dir::new();
    let fast = fast(&dir);
    let persona = super::super::persona::core();
    let config = fast.core().config().clone();
    assert!(config.system_prompt.starts_with(&persona));
    assert!(config.codex.instructions.starts_with(&persona));
    assert!(fast.set_persona("新的人设"));
    let swapped = fast.core().config().clone();
    assert!(swapped.codex.instructions.ends_with(config.codex.instructions.strip_prefix(persona.as_str()).unwrap()));
}
