import VoteProof.Weight
/-! The pocket (docs/BETTER.md, C): small money while more than a third is silent.
Each honest member signs small payments from one pocket as long as THEIR sum, as far as he has seen, is at most `c`. -/

namespace Vote.Pocket
open Classical
variable {M : Type}

/-- A small payment that a payee accepted: its value and the members whose signatures he holds. -/
structure Small (M : Type) where
  value : Nat
  by_ : M → Prop

def spent : List (Small M) → Nat
  | [] => 0
  | p :: ps => p.value + spent ps

/-- What member `m` signed, all together. -/
noncomputable def signed : List (Small M) → M → Nat
  | [], _ => 0
  | p :: ps, m => (if p.by_ m then p.value else 0) + signed ps m

/-- Bond times signed sum, over all honest members. -/
noncomputable def load (ps : List (Small M)) (bad : M → Prop) : List (M × Nat) → Nat
  | [] => 0
  | (m, w) :: l => (if bad m then 0 else w * signed ps m) + load ps bad l

theorem load_le {ps : List (Small M)} {bad : M → Prop} {c : Nat} (h : ∀ m, ¬ bad m → signed ps m ≤ c) (l : List (M × Nat)) :
    load ps bad l ≤ c * wt l (fun m => ¬ bad m) := by
  induction l with
  | nil => simp [load]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [load, wt]
    by_cases b : bad m
    · simp only [b, not_true, if_true, if_false]; rw [Nat.zero_add, Nat.zero_add]; exact ih
    · simp only [b, not_false_iff, if_true, if_false, Nat.mul_add]
      have := Nat.mul_le_mul_left w (h m b)
      rw [Nat.mul_comm c w]; omega

theorem load_cons (p : Small M) (ps : List (Small M)) (bad : M → Prop) (l : List (M × Nat)) :
    load (p :: ps) bad l = p.value * wt l (fun m => p.by_ m ∧ ¬ bad m) + load ps bad l := by
  induction l with
  | nil => simp [load, wt]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [load, wt, signed, ih, Nat.mul_add]
    by_cases b : bad m <;> by_cases s : p.by_ m <;> simp only [b, s, not_true, not_false_iff, and_true, and_false, if_true, if_false, Nat.mul_add, Nat.mul_zero, Nat.zero_add]
    all_goals (try rw [Nat.mul_comm w p.value])
    all_goals omega

theorem honest_part (l : List (M × Nat)) (P bad : M → Prop) : wt l P ≤ wt l (fun m => P m ∧ ¬ bad m) + wt l bad := by
  induction l with
  | nil => simp [wt]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [wt]
    by_cases b : bad m <;> by_cases s : P m <;> simp only [b, s, not_true, not_false_iff, and_true, and_false, if_true, if_false] <;> omega

theorem honest_whole (l : List (M × Nat)) (bad : M → Prop) : wt l (fun m => ¬ bad m) + wt l bad = total l := by
  unfold total
  induction l with
  | nil => simp [wt]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [wt]
    by_cases b : bad m <;> simp only [b, not_true, not_false_iff, if_true, if_false] <;> omega

theorem load_ge {bad : M → Prop} {l : List (M × Nat)} {g : Nat} : ∀ (ps : List (Small M)),
    (∀ p, p ∈ ps → g + wt l bad ≤ wt l p.by_) → spent ps * g ≤ load ps bad l := by
  intro ps
  induction ps with
  | nil => intro _; simp [spent]
  | cons p ps ih =>
    intro h
    rw [load_cons, spent, Nat.add_mul]
    have h1 := h p (by simp)
    have h2 := honest_part l p.by_ bad
    have := Nat.mul_le_mul_left p.value (show g ≤ wt l (fun m => p.by_ m ∧ ¬ bad m) by omega)
    have := ih fun q hq => h q (by simp [hq])
    omega

/-- **The bound.** `W` all bonds, `b` crooked bonds, every payee asks for signatures of weight at least `w`.
Then all accepted payments together are at most `c (W - b) / (w - b)`: for every cut of the network, every order and every
number of copies of the phone, because neither time nor messages occur here. -/
theorem pocket_bound {l : List (M × Nat)} {bad : M → Prop} {c w : Nat} {ps : List (Small M)}
    (own : ∀ m, ¬ bad m → signed ps m ≤ c) (payee : ∀ p, p ∈ ps → w ≤ wt l p.by_) (hw : wt l bad ≤ w) :
    spent ps * (w - wt l bad) ≤ c * (total l - wt l bad) := by
  have h1 := load_ge (bad := bad) (l := l) (g := w - wt l bad) ps fun p hp => by have := payee p hp; omega
  have h2 := load_le own l
  have h3 := honest_whole l bad
  have : wt l (fun m => ¬ bad m) = total l - wt l bad := by omega
  rw [this] at h2
  exact Nat.le_trans h1 h2

/-- **The cover is never overdrawn** when the members use `c <= D (w - b) / (W - b)` and the payee asks for more than the crooks have. -/
theorem cover_is_enough {l : List (M × Nat)} {bad : M → Prop} {c w D : Nat} {ps : List (Small M)}
    (own : ∀ m, ¬ bad m → signed ps m ≤ c) (payee : ∀ p, p ∈ ps → w ≤ wt l p.by_) (hw : wt l bad < w)
    (hc : c * (total l - wt l bad) ≤ D * (w - wt l bad)) : spent ps ≤ D :=
  Nat.le_of_mul_le_mul_right (Nat.le_trans (pocket_bound own payee (Nat.le_of_lt hw)) hc) (by omega)

/-- With at most a third crooked the members need not know how many are crooked:
`2 c W <= D (3 w - W)` is enough. The bound with the worst case, a third, holds for every smaller number. -/
theorem cover_is_enough_third {l : List (M × Nat)} {bad : M → Prop} {c w D : Nat} {ps : List (Small M)}
    (own : ∀ m, ¬ bad m → signed ps m ≤ c) (payee : ∀ p, p ∈ ps → w ≤ wt l p.by_) (a1 : 3 * wt l bad ≤ total l)
    (h1 : total l < 3 * w) (h2 : w ≤ total l) (hc : 2 * (c * total l) ≤ D * (3 * w - total l)) : spent ps ≤ D := by
  refine cover_is_enough own payee (by omega) ?_
  have hcD : c ≤ D := by
    have : D * (3 * w - total l) ≤ D * (2 * total l) := Nat.mul_le_mul_left D (by omega)
    have e : 2 * (c * total l) = c * (2 * total l) := by rw [Nat.mul_left_comm]
    exact Nat.le_of_mul_le_mul_right (by rw [← e]; exact Nat.le_trans hc this) (by omega : 0 < 2 * total l)
  -- write everything three times as large; g is what the crooks lack to a third
  obtain ⟨g, hg⟩ : ∃ g, total l = 3 * wt l bad + g := ⟨total l - 3 * wt l bad, by omega⟩
  have e1 : 3 * (total l - wt l bad) = 2 * total l + g := by omega
  have e2 : 3 * (w - wt l bad) = (3 * w - total l) + g := by omega
  have k1 : 3 * (c * (total l - wt l bad)) = 2 * (c * total l) + c * g := by
    rw [Nat.mul_left_comm, e1, Nat.mul_add, Nat.mul_left_comm]
  have k2 : 3 * (D * (w - wt l bad)) = D * (3 * w - total l) + D * g := by
    rw [Nat.mul_left_comm, e2, Nat.mul_add]
  have := Nat.mul_le_mul_right g hcD
  omega

end Vote.Pocket
