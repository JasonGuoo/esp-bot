/-!
# OpenCode route failure policy (server/bot-server/src-tauri/src/harness/routing.rs)

`Failure::permits_route_change` decides whether a failed turn may move to the next
model route. `RoutingState::record` sets that route's cooldown: `retry_at = at +
(retry_after_ms or a default by kind)`, using saturating u64 arithmetic.
`retryAfterMs` hints are clamped to 1 000..604 800 000. `HarnessConfig::validate`
bounds quota_cooldown_secs to 1..604 800 and rate_limit_cooldown_secs to 1..3 600.
Classification from provider text (`classify`) is not modelled; the kind is an input.
-/
namespace Xiaodai.Routing

inductive Kind | quota | rateLimited | auth | config | transport | headersTimeout | upstream | cancelled
  deriving DecidableEq, Repr

structure Failure where
  kind : Kind
  status : Option Nat
  retryAfter : Option Nat

structure Cfg where
  quotaSecs : Nat
  rateSecs : Nat
  fallbackOnRateLimit : Bool

def Cfg.valid (c : Cfg) : Prop := 1 ≤ c.quotaSecs ∧ c.quotaSecs ≤ 604800 ∧ 1 ≤ c.rateSecs ∧ c.rateSecs ≤ 3600

def is5xx : Option Nat → Bool
  | some s => decide (500 ≤ s ∧ s ≤ 599)
  | none => false

def permits (f : Failure) (c : Cfg) : Bool :=
  match f.kind with
  | .quota => true
  | .rateLimited => c.fallbackOnRateLimit
  | .headersTimeout | .auth | .config | .transport => true
  | .upstream => is5xx f.status
  | .cancelled => false

def defaultMs (f : Failure) (c : Cfg) : Nat :=
  match f.kind with
  | .quota => c.quotaSecs * 1000
  | .rateLimited => c.rateSecs * 1000
  | .headersTimeout | .auth | .config => 300000
  | .transport => 45000
  | .upstream => if is5xx f.status then 45000 else 0
  | .cancelled => 0

def clampHint (v : Nat) : Nat := min (max v 1000) 604800000

def u64Max : Nat := 2 ^ 64 - 1
def satAdd (a b : Nat) : Nat := min (a + b) u64Max

/-- `retry_after_ms` arrives already clamped by `classify`. -/
def retryAt (now : Nat) (f : Failure) (c : Cfg) : Nat :=
  satAdd now ((f.retryAfter.map clampHint).getD (defaultMs f c))

theorem clamp_bounds (v : Nat) : 1000 ≤ clampHint v ∧ clampHint v ≤ 604800000 := by
  unfold clampHint; omega

/-- No hot loop: whenever a failure moves the turn to another route, the failed route
is cooled down by at least one second (unless the clock is already at u64::MAX). -/
theorem permits_implies_cooldown (now : Nat) (f : Failure) (c : Cfg) (hc : c.valid)
    (hp : permits f c = true) (hat : now + 1000 ≤ u64Max) : now + 1000 ≤ retryAt now f c := by
  obtain ⟨hq1, -, hr1, -⟩ := hc
  unfold retryAt satAdd
  cases hr : f.retryAfter with
  | some v => have := clamp_bounds v; simp; omega
  | none =>
    simp only [Option.map_none, Option.getD_none]
    unfold permits at hp
    unfold defaultMs
    -- upstream is permitted only for 5xx; cancelled is never permitted.
    cases hk : f.kind <;> simp only [hk] at hp ⊢ <;> first | omega | (simp at hp) | (simp [hp]; omega)

/-- Default cooldowns stay at or under one week, so a route always becomes eligible again. -/
theorem default_bounded (f : Failure) (c : Cfg) (hc : c.valid) : defaultMs f c ≤ 604800000 := by
  obtain ⟨-, hq2, -, hr2⟩ := hc
  unfold defaultMs
  cases f.kind <;> simp <;> try omega
  split <;> omega

/-- A cancelled turn and a non-5xx upstream error are never replayed on another route
(an interrupted tool-using turn must not be re-run on a different model). -/
theorem no_replay_cancelled (f : Failure) (c : Cfg) (h : f.kind = .cancelled) : permits f c = false := by
  simp [permits, h]

theorem no_replay_unknown_upstream (f : Failure) (c : Cfg) (h : f.kind = .upstream)
    (hs : is5xx f.status = false) : permits f c = false := by
  simp [permits, h, hs]

/-- A rate limit only switches routes when the config opts in. -/
theorem rate_limit_needs_opt_in (f : Failure) (c : Cfg) (h : f.kind = .rateLimited) :
    permits f c = c.fallbackOnRateLimit := by
  simp [permits, h]

/-- The retry time never goes backwards, even at u64 saturation. -/
theorem retry_not_before_failure (now : Nat) (f : Failure) (c : Cfg) (hat : now ≤ u64Max) :
    now ≤ retryAt now f c := by
  unfold retryAt satAdd; omega

end Xiaodai.Routing
