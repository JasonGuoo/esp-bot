//! The real splitter agrees with the Lean model's spot checks
//! (formal/lean/XiaodaiProofs/Splitter.lean, `example : boundary ...`) and
//! the proved properties hold for these concrete inputs.
use fast_responder::splitter::SentenceSplitter;

fn split(max: usize, text: &str) -> (Vec<String>, Option<String>) {
    let mut s = SentenceSplitter::new(max);
    let out = s.push(text);
    (out, s.flush())
}

#[test]
fn hard_stop_followed_by_text_commits() {
    // boundary 8 [other, hardCloser, other] = some 2
    assert_eq!(split(8, "好。呀"), (vec!["好。".to_owned()], Some("呀".to_owned())));
}

#[test]
fn trailing_hard_stop_waits_for_a_possible_closer() {
    // boundary 8 [other, hardCloser] = none
    let mut s = SentenceSplitter::new(8);
    assert!(s.push("好。").is_empty());
    assert_eq!(s.flush().as_deref(), Some("好。"));
}

#[test]
fn newline_commits_immediately() {
    // boundary 8 [other, newline] = some 2
    let mut s = SentenceSplitter::new(8);
    assert_eq!(s.push("好\n"), vec!["好".to_owned()]);
}

#[test]
fn closers_attach_to_the_sentence() {
    // boundary 8 [other, hardCloser, closer, other] = some 3
    assert_eq!(split(8, "好。」呀").0, vec!["好。」".to_owned()]);
}

#[test]
fn forced_break_at_the_limit() {
    // boundary 8 (replicate 8 other) = some 8; boundary_forced_le_max
    assert_eq!(split(8, "一二三四五六七八九").0, vec!["一二三四五六七八".to_owned()]);
    // max_chars below 8 is clamped to 8.
    assert_eq!(split(3, "一二三四五六七八九").0, vec!["一二三四五六七八".to_owned()]);
}

#[test]
fn forced_break_prefers_the_last_soft_break() {
    // boundary 12 (replicate 7 other ++ [soft] ++ replicate 6 other) = some 8
    assert_eq!(split(12, "一二三四五六七，八九十一二三").0, vec!["一二三四五六七，".to_owned()]);
}
