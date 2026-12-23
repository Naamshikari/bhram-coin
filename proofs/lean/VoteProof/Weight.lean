/-! Bonded weight. A member list is a list of (member, bond). -/

namespace Vote
open Classical

/-- Bond of all members of `l` for whom `P` holds. -/
noncomputable def wt {M : Type} : List (M × Nat) → (M → Prop) → Nat
  | [], _ => 0
  | (m, w) :: l, P => (if P m then w else 0) + wt l P

/-- All bonds of the list, crooked and silent ones included. -/
noncomputable def total {M : Type} (l : List (M × Nat)) : Nat := wt l (fun _ => True)

/-- A quorum: more than two thirds of all bonds. -/
def Quorum {M : Type} (l : List (M × Nat)) (P : M → Prop) : Prop := 2 * total l < 3 * wt l P

variable {M : Type}

theorem wt_mono {l : List (M × Nat)} {P Q : M → Prop} (h : ∀ m, P m → Q m) : wt l P ≤ wt l Q := by
  induction l with
  | nil => simp [wt]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [wt]
    by_cases hp : P m
    · have := h m hp
      simp only [hp, this, if_true]; omega
    · by_cases hq : Q m <;> simp only [hp, hq, if_true, if_false] <;> omega

theorem wt_inter (l : List (M × Nat)) (P Q : M → Prop) :
    wt l P + wt l Q ≤ total l + wt l (fun m => P m ∧ Q m) := by
  induction l with
  | nil => simp [wt, total]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    simp only [wt, total] at ih ⊢
    by_cases hp : P m <;> by_cases hq : Q m <;>
      simp only [hp, hq, if_true, if_false, and_true, and_false, and_self] <;> omega

theorem Quorum.mono {l : List (M × Nat)} {P Q : M → Prop} (h : ∀ m, P m → Q m) (q : Quorum l P) :
    Quorum l Q := by
  have := wt_mono (l := l) h
  unfold Quorum at *; omega

/-- Two quorums of one list share more than a third of the bonds. -/
theorem two_quorums {l : List (M × Nat)} {P Q : M → Prop} (hp : Quorum l P) (hq : Quorum l Q) :
    total l < 3 * wt l (fun m => P m ∧ Q m) := by
  have := wt_inter l P Q
  unfold Quorum at *; omega

/-- If a group `B` has at most a third, two quorums share a member outside `B`. -/
theorem overlap {l : List (M × Nat)} {P Q B : M → Prop} (hb : 3 * wt l B ≤ total l)
    (hp : Quorum l P) (hq : Quorum l Q) : ∃ m, P m ∧ Q m ∧ ¬ B m := by
  apply Classical.byContradiction
  intro h
  have h' : ∀ m, (P m ∧ Q m) → B m := fun m ⟨a, b⟩ => Classical.byContradiction fun c => h ⟨m, a, b, c⟩
  have := wt_mono (l := l) h'
  have := two_quorums hp hq
  omega

/-- A quorum has a member outside a group of less than a third. -/
theorem quorum_honest {l : List (M × Nat)} {P B : M → Prop} (hb : 3 * wt l B ≤ total l)
    (hp : Quorum l P) : ∃ m, P m ∧ ¬ B m := by
  obtain ⟨m, a, _, c⟩ := overlap hb hp hp
  exact ⟨m, a, c⟩

/-- Half of a quorum has a member outside a group of less than a third. -/
theorem half_honest {l : List (M × Nat)} {P H B : M → Prop} (hb : 3 * wt l B ≤ total l)
    (hp : Quorum l P) (hh : wt l P ≤ 2 * wt l H) : ∃ m, H m ∧ ¬ B m := by
  apply Classical.byContradiction
  intro h
  have h' : ∀ m, H m → B m := fun m a => Classical.byContradiction fun c => h ⟨m, a, c⟩
  have := wt_mono (l := l) h'
  unfold Quorum at hp; omega

end Vote
