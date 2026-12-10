/-!
# Sentence splitter boundary (server/xiaodai-core/src/splitter.rs, `SentenceSplitter::boundary`)

Characters are abstracted to their class. Markdown links are not modelled (the
Rust code returns `None` on an unclosed `[` and lets `flush` handle it).
Positions count characters, not UTF-8 bytes.

* `hardCloser` is `。！？!?`: HARD and also a CLOSER.
* `newline` is `\n`: HARD but not a CLOSER, and it never waits for closers.
* `closer` is `”’」』）)】"'…`.
* `soft` is `，、,；;：: ` and space.
-/
namespace Xiaodai.Splitter

inductive Cls | hardCloser | newline | closer | soft | other
  deriving DecidableEq, Repr

def isHard : Cls → Bool
  | .hardCloser | .newline => true
  | _ => false

def isCloser : Cls → Bool
  | .hardCloser | .closer => true
  | _ => false

/-- Attach trailing closers after a HARD char. At end of input only `\n` commits;
other HARD chars wait, because a closer such as 」 may still arrive. -/
def attach (nl : Bool) : List Cls → Nat → Option Nat
  | [], e => if nl then some e else none
  | c :: rest, e => if isCloser c then attach nl rest (e + 1) else some e

/-- The soft-break candidate after reading `c` at `pos` (a soft char counts once 8
characters have been read). -/
def nextSoft (c : Cls) (pos count : Nat) (ls : Option Nat) : Option Nat :=
  if c = .soft ∧ 8 ≤ count + 1 then some (pos + 1) else ls

def go (maxChars : Nat) : List Cls → Nat → Nat → Option Nat → Option Nat
  | [], _, _, _ => none
  | c :: rest, pos, count, lastSoft =>
    if isHard c then attach (c == .newline) rest (pos + 1)
    else if maxChars ≤ count + 1 then some ((nextSoft c pos count lastSoft).getD (pos + 1))
    else go maxChars rest (pos + 1) (count + 1) (nextSoft c pos count lastSoft)

/-- `SentenceSplitter::new` clamps `max_chars` to at least 8. -/
def boundary (maxChars : Nat) (s : List Cls) : Option Nat :=
  go (max maxChars 8) s 0 0 none

theorem go_hard {m : Nat} {c : Cls} {rest : List Cls} {pos count : Nat} {ls : Option Nat}
    (h : isHard c = true) : go m (c :: rest) pos count ls = attach (c == .newline) rest (pos + 1) := by
  simp [go, h]

theorem go_soft {m : Nat} {c : Cls} {rest : List Cls} {pos count : Nat} {ls : Option Nat}
    (h : isHard c = false) : go m (c :: rest) pos count ls =
      if m ≤ count + 1 then some ((nextSoft c pos count ls).getD (pos + 1))
      else go m rest (pos + 1) (count + 1) (nextSoft c pos count ls) := by
  simp [go, h]

theorem nextSoft_cases {c : Cls} {pos count : Nat} {ls : Option Nat} {x : Nat}
    (h : nextSoft c pos count ls = some x) : x = pos + 1 ∨ ls = some x := by
  unfold nextSoft at h
  split at h
  · left; simp at h; omega
  · right; exact h

theorem getD_cases (o : Option Nat) (d : Nat) : o.getD d = d ∨ o = some (o.getD d) := by
  cases o <;> simp

theorem attach_bounds {nl : Bool} {s : List Cls} {e r : Nat}
    (h : attach nl s e = some r) : e ≤ r ∧ r ≤ e + s.length := by
  induction s generalizing e with
  | nil =>
    cases nl <;> simp [attach] at h
    omega
  | cons c rest ih =>
    simp only [attach] at h
    split at h
    · have := ih h; simp; omega
    · simp at h; subst h; simp

theorem go_bounds {m : Nat} {s : List Cls} {pos count : Nat} {ls : Option Nat} {e : Nat}
    (hls : ∀ x, ls = some x → x ≤ pos ∧ 0 < x)
    (h : go m s pos count ls = some e) : 0 < e ∧ e ≤ pos + s.length := by
  induction s generalizing pos count ls with
  | nil => simp [go] at h
  | cons c rest ih =>
    have hn : ∀ x, nextSoft c pos count ls = some x → x ≤ pos + 1 ∧ 0 < x := by
      intro x hx
      rcases nextSoft_cases hx with h1 | h1
      · omega
      · have := hls x h1; omega
    cases hc : isHard c
    · rw [go_soft hc] at h
      split at h
      · simp only [Option.some.injEq] at h
        rcases getD_cases (nextSoft c pos count ls) (pos + 1) with h1 | h1
        · rw [h1] at h; simp; omega
        · have := hn _ h1
          rw [h] at this
          simp; omega
      · have := ih hn h; simp; omega
    · rw [go_hard hc] at h
      have := attach_bounds h; simp; omega

/-- Progress: a reported boundary is non-empty and inside the buffer, so the
`while let Some(end) = self.boundary()` loop in `push` always shrinks the buffer
and terminates. -/
theorem boundary_progress {m : Nat} {s : List Cls} {e : Nat}
    (h : boundary m s = some e) : 0 < e ∧ e ≤ s.length := by
  have := go_bounds (m := max m 8) (s := s) (pos := 0) (count := 0) (ls := none)
    (by intro x hx; cases hx) h
  omega

theorem go_some_of_long {m : Nat} {s : List Cls} {pos count : Nat} {ls : Option Nat}
    (hno : ∀ c ∈ s, isHard c = false) (hlen : m ≤ count + s.length) (hm : count < m) :
    (go m s pos count ls).isSome := by
  induction s generalizing pos count ls with
  | nil => simp at hlen; omega
  | cons c rest ih =>
    have hc : isHard c = false := hno c (by simp)
    rw [go_soft hc]
    split
    · simp
    · apply ih
      · intro x hx; exact hno x (by simp [hx])
      · simp at hlen; omega
      · omega

/-- No unbounded buffering: text without sentence punctuation is force-split once
`max(max_chars, 8)` characters have accumulated. -/
theorem boundary_forced {m : Nat} {s : List Cls}
    (hno : ∀ c ∈ s, isHard c = false) (hlen : max m 8 ≤ s.length) :
    (boundary m s).isSome := by
  unfold boundary
  exact go_some_of_long hno (by omega) (by omega)

theorem go_le_max {m : Nat} {s : List Cls} {pos count : Nat} {ls : Option Nat} {e : Nat}
    (hno : ∀ c ∈ s, isHard c = false) (hc : count < m)
    (hls : ∀ x, ls = some x → x ≤ pos) (hpos : count = pos)
    (h : go m s pos count ls = some e) : e ≤ m := by
  induction s generalizing pos count ls with
  | nil => simp [go] at h
  | cons c rest ih =>
    have hc' : isHard c = false := hno c (by simp)
    have hn : ∀ x, nextSoft c pos count ls = some x → x ≤ pos + 1 := by
      intro x hx
      rcases nextSoft_cases hx with h1 | h1
      · omega
      · have := hls x h1; omega
    rw [go_soft hc'] at h
    split at h
    · simp only [Option.some.injEq] at h
      rcases getD_cases (nextSoft c pos count ls) (pos + 1) with h1 | h1
      · rw [h1] at h; omega
      · have := hn _ h1; rw [h] at this; omega
    · exact ih (fun x hx => hno x (by simp [hx])) (by omega) hn (by omega) h

/-- Without HARD punctuation a forced chunk never exceeds the limit (it ends at
the last eligible soft break or exactly at the limit). -/
theorem boundary_forced_le_max {m : Nat} {s : List Cls} {e : Nat}
    (hno : ∀ c ∈ s, isHard c = false) (h : boundary m s = some e) : e ≤ max m 8 := by
  unfold boundary at h
  exact go_le_max hno (by omega) (by intro x hx; cases hx) rfl h

/-- `push` uses `split_off(end)`: the sentence and the rest re-concatenate to the buffer. -/
theorem split_lossless (s : List Cls) (e : Nat) : s.take e ++ s.drop e = s :=
  List.take_append_drop e s

-- Executable spot checks mirroring splitter unit tests.
example : boundary 8 [.other, .hardCloser, .other] = some 2 := by decide
example : boundary 8 [.other, .hardCloser] = none := by decide
example : boundary 8 [.other, .newline] = some 2 := by decide
example : boundary 8 [.other, .hardCloser, .closer, .other] = some 3 := by decide
example : boundary 8 (List.replicate 8 .other) = some 8 := by decide
example : boundary 12 (List.replicate 7 .other ++ [.soft] ++ List.replicate 6 .other) = some 8 := by decide

end Xiaodai.Splitter
