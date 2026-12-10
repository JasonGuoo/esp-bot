/-!
# Persona source resolution (server/bot-server/src-tauri/src/brain/persona/store.rs)

`PersonaDirs::candidates` lists Env (XIAODAI_PERSONA_DIR), then Override
(config_dir/persona/xiaodai), then Bundled, keeping only directories that hold
persona.json. `PersonaStore::load` takes the first candidate that validates and
falls back to the compiled-in set. `PersonaStore::reload` re-reads only the top
candidate. If that candidate is invalid, reload keeps the current snapshot and sets
`last_error`. Validation (`load_dir`) is abstracted to a Boolean per candidate.
-/
namespace Xiaodai.Persona

inductive Source | env | override | bundled | compiledIn
  deriving DecidableEq, Repr

structure Candidate where
  source : Source
  valid : Bool
  deriving DecidableEq, Repr

/-- Result of `load`: chosen source plus the sources recorded as fallbacks. -/
def load : List Candidate → Source × List Source
  | [] => (.compiledIn, [])
  | c :: rest =>
    if c.valid then (c.source, [])
    else let (s, f) := load rest; (s, c.source :: f)

structure Store where
  current : Source
  lastError : Bool
  deriving DecidableEq, Repr

def reload (cands : List Candidate) (st : Store) : Store × Bool :=
  match cands with
  | [] => ({ current := .compiledIn, lastError := false }, true)
  | c :: _ => if c.valid then ({ current := c.source, lastError := false }, true)
              else ({ st with lastError := true }, false)

/-- `load` never picks an invalid candidate. -/
theorem load_valid (cs : List Candidate) :
    (load cs).1 = .compiledIn ∨ ∃ c ∈ cs, c.valid = true ∧ c.source = (load cs).1 := by
  induction cs with
  | nil => simp [load]
  | cons c rest ih =>
    by_cases hv : c.valid
    · right; exact ⟨c, by simp, hv, by simp [load, hv]⟩
    · simp only [load, hv]
      rcases ih with h | ⟨d, hd, hdv, hds⟩
      · left; simpa using h
      · right; exact ⟨d, by simp [hd], hdv, by simpa using hds⟩

/-- Precedence: the first valid candidate wins. Every candidate before it is recorded
as a fallback, and none after it is. -/
theorem load_first_valid (pre : List Candidate) (c : Candidate) (post : List Candidate)
    (hpre : ∀ d ∈ pre, d.valid = false) (hc : c.valid = true) :
    load (pre ++ c :: post) = (c.source, pre.map Candidate.source) := by
  induction pre with
  | nil => simp [load, hc]
  | cons d rest ih =>
    have hd : d.valid = false := hpre d (by simp)
    have := ih (fun x hx => hpre x (by simp [hx]))
    simp [load, hd, this]

/-- With no valid candidate the compiled-in persona is used and every candidate is
a recorded fallback, so load is total. -/
theorem load_all_invalid (cs : List Candidate) (h : ∀ c ∈ cs, c.valid = false) :
    load cs = (.compiledIn, cs.map Candidate.source) := by
  induction cs with
  | nil => rfl
  | cons c rest ih =>
    have hc : c.valid = false := h c (by simp)
    simp [load, hc, ih (fun x hx => h x (by simp [hx]))]

/-- An invalid reload keeps the current snapshot (only `last_error` changes). -/
theorem reload_invalid_keeps (c : Candidate) (rest : List Candidate) (st : Store)
    (h : c.valid = false) :
    (reload (c :: rest) st).1.current = st.current ∧ (reload (c :: rest) st).1.lastError = true ∧
    (reload (c :: rest) st).2 = false := by
  simp [reload, h]

/-- A successful reload clears `last_error` and selects the top candidate. -/
theorem reload_valid (c : Candidate) (rest : List Candidate) (st : Store) (h : c.valid = true) :
    reload (c :: rest) st = ({ current := c.source, lastError := false }, true) := by
  simp [reload, h]

/-- Reload never adopts an invalid source. -/
theorem reload_sound (cs : List Candidate) (st : Store) :
    (reload cs st).1.current = st.current ∨ (reload cs st).1.current = .compiledIn ∨
    ∃ c ∈ cs, c.valid = true ∧ c.source = (reload cs st).1.current := by
  cases cs with
  | nil => simp [reload]
  | cons c rest =>
    by_cases h : c.valid
    · right; right; exact ⟨c, by simp, h, by simp [reload, h]⟩
    · left; simp [reload, h]

/-- When the top candidate is valid, reload agrees with a fresh load.
(Editing the override and reloading gives what a restart would give.) -/
theorem reload_agrees_with_load (c : Candidate) (rest : List Candidate) (st : Store)
    (h : c.valid = true) : (reload (c :: rest) st).1.current = (load (c :: rest)).1 := by
  simp [reload, load, h]

/-- Divergence that is intended and documented: a broken override makes `load` fall
through to Bundled, while `reload` keeps the running snapshot instead. -/
example : load [⟨.override, false⟩, ⟨.bundled, true⟩] = (.bundled, [.override]) := by decide
example : (reload [⟨.override, false⟩, ⟨.bundled, true⟩] ⟨.override, false⟩).1
    = ⟨.override, true⟩ := by decide

end Xiaodai.Persona
