import VoteProof.Progress
/-! Rules Q1 to Q3: every note has its own week. What can hold an owner's note, what can move its week, and when it ends at the latest. -/

namespace Vote
open Classical
variable {N : Net} {s : State N}

/-- Q3, the duty: no record leaves a note stuck whose week (and at least `d` records) is over. `FreeOK` alone only says when freeing is allowed. -/
def FreesWhenDue (s : State N) (d : Nat) : Prop :=
  ∀ h k n, k < s.closed → h + N.lag + d ≤ k + 1 → FreeOK s h k (s.clock (k + 1)) n → ¬ Stuck (s.rcd (k + 1)) (k + 1) n

/-- **An honest owner is not held while his payment runs.** He signed nothing else for these notes: whoever else is in a quarrel, none of his
notes is stuck before his payment runs out. -/
theorem honest_not_stuck (i : Inv s) {x : N.Pay} (ha : Alone x) (hf : ¬ Final s x) {k : Nat} (hm : Matches (s.rcd k) x)
    (hfit : ∀ j, k ≤ j → j ≤ s.closed → N.fit j x) {j : Nat} (h1 : k ≤ j) (h2 : j ≤ s.closed) (h3 : j < N.last x) : ¬ Quarrelled s j x := by
  rintro ⟨n, un, h⟩
  exact stuck_blocks h un h3 (Nat.le_refl _) ⟨never_frozen i ha hf hm hfit j h1 h2 (by omega), hfit j h1 h2⟩

/-- Who ran out is taken in by no record any more. -/
theorem old_holder (hc : Chain s) {p : N.Pay} {n : N.Note} {h : Nat} (hl : N.last p ≤ h) :
    ∀ d, h + d ≤ s.closed → (s.rcd (h + d)).held p n → ∀ j, h ≤ j → j ≤ h + d → (s.rcd j).held p n := by
  intro d
  induction d with
  | zero => intro _ hd j h1 h2; have : j = h := by omega
            subst this; exact hd
  | succ d ih =>
    intro hk hd j h1 h2
    by_cases e : j = h + (d + 1)
    · subst e; exact hd
    · obtain ⟨_, _, _, _, _, Q, held', _, _, _, _, _, _, _, hh', hh, _⟩ := hc.2 (h + d) (by omega)
      have hd : (s.rcd (h + d + 1)).held p n := hd
      refine ih (by omega) ?_ j h1 (by omega)
      rcases ((hh' p n).1 ((hh p n).1 hd).1).1 with z | ⟨_, ⟨_, z, _⟩, _⟩
      · exact z
      · omega

/-- **Nobody is held for ever.** Whatever the owner signed and whatever others sign: once the last epoch of a payment is over (record `h`),
no record made a week later holds a note for it. New payments, other quarrels and bars change nothing. -/
theorem held_ends (hc : Chain s) {d : Nat} (hw : FreesWhenDue s d) {p : N.Pay} {n : N.Note} {h k : Nat} (hl : N.last p ≤ h)
    (h1 : h + 1 ≤ k) (h2 : h + N.lag ≤ k) (h3 : h + N.lag + d ≤ k + 1) (hk : k < s.closed)
    (ht : s.clock (h + N.lag) + N.W ≤ s.clock (k + 1)) : ¬ (s.rcd (k + 1)).held p n := by
  intro hd
  have old := old_holder hc hl (k + 1 - h) (by omega) (by rw [show h + (k + 1 - h) = k + 1 by omega]; exact hd)
  refine hw h k n hk h3 ⟨h1, h2, fun j a b => ⟨p, old j a (by omega), Or.inl (by omega)⟩, ht⟩ ⟨p, hd, Or.inl (by omega)⟩

/-- **No new payment moves the week.** The row of records in which a note is stuck breaks in three ways only: the record frees the note, it shows a
new final payment that strikes the holder or the one who blocks him, or a bar on the holder is lifted. -/
theorem week_not_moved (hc : Chain s) {k : Nat} (hk : k < s.closed) {n : N.Note} (h : Stuck (s.rcd k) k n) :
    Stuck (s.rcd (k + 1)) (k + 1) n ∨ (s.rcd k).ver n < (s.rcd (k + 1)).ver n ∨
    (∃ p z, (s.rcd k).held p n ∧ (s.rcd (k + 1)).spent z ∧ ¬ (s.rcd k).spent z ∧ (z = p ∨ Rival z p ∨ ∃ q, (z = q ∨ Rival z q) ∧ Rival q p)) ∨
    ∃ p, (s.rcd k).held p n ∧ N.bars k p ∧ ¬ N.bars (k + 1) p := by
  apply Classical.byContradiction
  intro no
  simp only [not_or] at no
  obtain ⟨no1, no2, no3, no4⟩ := no
  have g := good hc k (by omega)
  obtain ⟨_, _, _, _, _, Q, held', _, _, _, _, _, _, hsp, hh', hh, hv, _⟩ := hc.2 k hk
  -- a holder stays, unless a newly shown payment strikes him or his note is freed
  have stay : ∀ q m, (s.rcd k).held q m → (∀ z, (s.rcd (k + 1)).spent z → ¬ (s.rcd k).spent z → z ≠ q ∧ ¬ Rival z q) → ¬ Q m →
      (s.rcd (k + 1)).held q m := by
    intro q m hq a nq
    refine (hh q m).2 ⟨(hh' q m).2 ⟨Or.inl hq, fun b => ?_, fun z b c => ?_⟩, nq⟩
    · by_cases o : (s.rcd k).spent q
      · exact g.apart q q m hq o (g.held q m hq).1
      · exact (a q b o).1 rfl
    · by_cases o : (s.rcd k).spent z
      · obtain ⟨_, m', u, v, w⟩ := c
        rcases g.whole q m hq m' v with y | y
        · exact g.apart q z m' y o u
        · have := g.spent z o m' u; omega
      · exact (a z b o).2 c
  obtain ⟨p, hp, why⟩ := h
  have nQ : ¬ Q n := fun q => no2 (by have := (hv n).1 q; omega)
  have hp' := stay p n hp (fun z a b => ⟨fun e => no3 ⟨p, z, hp, a, b, Or.inl e⟩, fun e => no3 ⟨p, z, hp, a, b, Or.inr (Or.inl e)⟩⟩) nQ
  refine no1 ⟨p, hp', ?_⟩
  rcases why with w | w | w
  · left; omega
  · right; left
    apply Classical.byContradiction
    intro b; exact no4 ⟨p, hp, w, b⟩
  · right; right
    intro pm
    have cur : ∀ m, N.uses p m → N.ver p m = (s.rcd k).ver m := fun m um => by
      have e := pm.1 m um
      rcases g.whole p n hp m um with y | y
      · exact (g.held p m y).2
      · have := ver_grows hc m (i := k) (k + 1) (Nat.le_succ k) hk; omega
    refine w ⟨cur, fun q m um hq => ?_, fun z m um uz hz => pm.2.2 z m um uz ((hsp z).2 (Or.inl hz))⟩
    apply Classical.byContradiction
    intro ne
    have e := pm.1 m um
    have vq := g.held q m hq
    have vp := cur m um
    have nq : ¬ Q m := fun q => by have := (hv m).1 q; omega
    have rv : Rival q p := ⟨ne, m, vq.1, um, by rw [vq.2, vp]⟩
    exact ne (pm.2.1 q m um (stay q m hq (fun z a b => ⟨fun e => no3 ⟨p, z, hp, a, b, Or.inr (Or.inr ⟨q, Or.inl e, rv⟩)⟩,
      fun e => no3 ⟨p, z, hp, a, b, Or.inr (Or.inr ⟨q, Or.inr e, rv⟩)⟩⟩) nq))

/-- **One quarrel, not one after the other.** Once a payment stood in two records and is free to go in the second, nobody can bring a rival against
it: its notes are not stuck again before it runs out, whatever the owner signs. -/
theorem no_second_row (hc : Chain s) {p : N.Pay} {n : N.Note} {u : Nat} (h1 : (s.rcd (u + 1)).held p n)
    (hq : ¬ Stuck (s.rcd (u + 1)) (u + 1) n) (hb : ∀ j, u ≤ j → j ≤ s.closed → N.fit j p) :
    ∀ d, u + 1 + d ≤ s.closed → u + 1 + d < N.last p → (∀ j, u ≤ j → j ≤ u + 1 + d → (s.rcd j).held p n) →
      Permits (s.rcd (u + 1 + d)) p ∧ ¬ Stuck (s.rcd (u + 1 + d)) (u + 1 + d) n := by
  intro d
  induction d with
  | zero =>
    intro _ _ _
    refine ⟨?_, hq⟩
    apply Classical.byContradiction
    intro b; exact hq ⟨p, h1, Or.inr (Or.inr b)⟩
  | succ d ih =>
    intro hk hl hd
    obtain ⟨pm, _⟩ := ih (by omega) (by omega) fun j a b => hd j a (by omega)
    obtain ⟨j, hj⟩ : ∃ j, j = u + 1 + d := ⟨_, rfl⟩
    have ej : u + 1 + (d + 1) = j + 1 := by omega
    rw [ej] at hk hl hd ⊢
    rw [← hj] at pm
    have g := good hc j (by omega)
    have g' := good hc (j + 1) hk
    have gi := good hc (j - 1) (by omega)
    have un := (g.held p n (hd j (by omega) (by omega))).1
    have mt := permitted_not_freed hc hk pm (hb j (by omega) (by omega)) (Nat.lt_succ_self j) (by omega)
    -- he stood at every note of his in the two records before
    have at1 : ∀ m, N.uses p m → (s.rcd j).held p m := fun m um =>
      (g.whole p n (hd j (by omega) (by omega)) m um).resolve_right fun w => by have := pm.1 m um; omega
    have at0 : ∀ m, N.uses p m → (s.rcd (j - 1)).held p m := fun m um =>
      (gi.whole p n (hd (j - 1) (by omega) (by omega)) m um).resolve_right fun w => by
        have := pm.1 m um; have := ver_grows hc m (i := j - 1) j (by omega) (by omega); omega
    have pn : Permits (s.rcd (j + 1)) p := by
      obtain ⟨_, _, _, _, _, Q, held', _, _, _, _, _, _, _, hh', hh, _⟩ := hc.2 j (by omega)
      refine ⟨mt, fun q m um hqm => ?_, fun z m um uz hz => ?_⟩
      · obtain ⟨hq', _⟩ := (hh q m).1 hqm
        rcases ((hh' q m).1 hq').1 with y | ⟨uq, ⟨_, _, c⟩, _⟩
        · exact pm.2.1 q m um y
        · rcases c with ⟨c, _⟩ | ⟨i, e, c, _⟩
          · exact (c.2.1 p m uq (at1 m um)).symm
          · have e : j - 1 = i := by omega
            exact (c.2.1 p m uq (e ▸ at0 m um)).symm
      · obtain ⟨_, a, b⟩ := (hh' p n).1 ((hh p n).1 (hd (j + 1) (by omega) (Nat.le_refl _))).1
        exact b z hz ⟨fun e => a (e ▸ hz), m, uz, um, (g'.spent z hz m uz).trans (mt m um).symm⟩
    refine ⟨pn, fun st => stuck_blocks st un hl (Nat.le_refl _) ⟨pn, hb (j + 1) (by omega) hk⟩⟩

end Vote
