/-! Synthetic demonstration file for MathResearch Studio. Uses core Lean only, no Mathlib. -/

namespace CollatzDemo

/-- The shortcut Collatz map. -/
def T (n : Nat) : Nat :=
  if n % 2 = 0 then n / 2 else (3 * n + 1) / 2

theorem T_even (m : Nat) : T (2 * m) = m := by
  unfold T
  split <;> omega

theorem T_odd (m : Nat) : T (2 * m + 1) = 3 * m + 2 := by
  unfold T
  split <;> omega

theorem trivial_cycle : T 1 = 2 ∧ T 2 = 1 := by
  decide

end CollatzDemo
