import VoteProof.Model
/-! The heart: from the history alone (which records follow from which reports) two rivals are never both final,
unless more than a third of some member list is provably guilty. No clock is used, and nothing is assumed about honesty. -/

namespace Vote
variable {N : Net} {s : State N}

/-- The records were made one after the other by the rules. -/
def Chain (s : State N) : Prop :=
  s.rcd 0 = Rec.empty N ∧ ∀ k, k < s.closed → Made s k (s.rcd (k + 1)) (s.clock (k + 1)) (s.made (k + 1))

/-- What a record says about a payment that was final: spent, held, or all its notes were freed. -/
def Names (r : Rec N) (x : N.Pay) : Prop := r.spent x ∨ r.held x ∨ ∀ n, N.uses x n → N.ver x n < r.ver n

theorem Rival.symm {x y : N.Pay} (h : Rival x y) : Rival y x := by
  obtain ⟨a, n, b, c, d⟩ := h
  exact ⟨fun e => a e.symm, n, c, b, d.symm⟩

/-- A record that names `x` does not permit a rival of `x`. -/
theorem names_blocks {r : Rec N} {x y : N.Pay} (h : Names r x) (hr : Rival x y) : ¬ Permits r y := by
  obtain ⟨hne, n, hx, hy, hv⟩ := hr
  intro ⟨hm, hp⟩
  rcases h with h | h | h
  · exact (hp x n hy hx).2 h
  · exact hne ((hp x n hy hx).1 h)
  · have := h n hx; have := hm n hy; omega

/-- In a quarrel every payment that spends one of its notes has run out, or meets another payment inside the quarrel. -/
theorem tied_blocks {r : Rec N} {h : Nat} {Q : N.Note → Prop}
    (hc : ∀ p n n', r.held p → N.uses p n → Q n → N.uses p n' → Q n')
    {n : N.Note} (ht : Tied r h n) : Q n → ∀ x, N.uses x n →
      N.last x ≤ h ∨ N.bars h x ∨ ∃ n' q, Q n' ∧ N.uses x n' ∧ N.uses q n' ∧ r.held q ∧ q ≠ x := by
  induction ht with
  | @two n p q hp hq hne up uq =>
    intro hQ x ux
    by_cases e : p = x
    · exact Or.inr (Or.inr ⟨n, q, hQ, ux, uq, hq, fun e' => hne (e.trans e'.symm)⟩)
    · exact Or.inr (Or.inr ⟨n, p, hQ, ux, up, hp, e⟩)
  | @over n p hp up hl =>
    intro hQ x ux
    by_cases e : p = x
    · subst e; exact Or.inl hl
    · exact Or.inr (Or.inr ⟨n, p, hQ, ux, up, hp, e⟩)
  | @barred n p hp up hb =>
    intro hQ x ux
    by_cases e : p = x
    · subst e; exact Or.inr (Or.inl hb)
    · exact Or.inr (Or.inr ⟨n, p, hQ, ux, up, hp, e⟩)
  | @hangs n n' p _ hp un un' ih =>
    intro hQ x ux
    by_cases e : p = x
    · subst e; exact ih (hc p n' n hp un' hQ un) p un
    · exact Or.inr (Or.inr ⟨n', p, hQ, ux, un', hp, e⟩)

/-- While a quarrel stands, no record permits a payment that touches it, in any later epoch. -/
theorem quarrel_not_permitted {h k T : Nat} {Q : N.Note → Prop} {held' : N.Pay → Prop}
    (hf : FreeOK s h k T Q held') {x : N.Pay} {n : N.Note} (hQ : Q n) (ux : N.uses x n)
    {j e : Nat} (h1 : h ≤ j) (h2 : j ≤ k) (h3 : j < e) (hl : e ≤ N.last x) : ¬ (Permits (s.rcd j) x ∧ N.fit j x) := by
  obtain ⟨_, _, ht, hc, hsame, _, _, hbar⟩ := hf
  intro ⟨⟨_, hp⟩, hft⟩
  rcases tied_blocks hc (ht n hQ) hQ x ux with h' | hb | ⟨n', q, hQ', ux', uq, hq, hne⟩
  · omega
  · exact N.barsFit j x (hbar j h1 h2 x ⟨n, hQ, ux⟩ hb) hft
  · exact hne ((hp q n' ux' uq).1 (((hsame j h1 h2).2 q ⟨n', hQ', uq⟩).2 hq))

/-- What holds in every record. -/
structure Good (s : State N) (j : Nat) : Prop where
  held : ∀ p, (s.rcd j).held p → Matches (s.rcd j) p
  spent : ∀ p, (s.rcd j).spent p → Matches (s.rcd j) p
  apart : ∀ p q n, (s.rcd j).held p → (s.rcd j).spent q → N.uses p n → N.uses q n → False
  real : ∀ p, (s.rcd j).spent p → ∃ e, e ≤ j ∧ FinalIn s e p

theorem good (hc : Chain s) : ∀ j, j ≤ s.closed → Good s j := by
  intro j
  induction j with
  | zero => intro _; constructor <;> (rw [hc.1]; intros; simp_all [Rec.empty])
  | succ k ih =>
    intro hk
    have g := ih (by omega)
    obtain ⟨inc, cont, tm, rl, shown, Q, held', _, _, _, _, hsh, _, hsp, hh', hh, hv, hQs, _⟩ := hc.2 k hk
    have hsm : ∀ p, (s.rcd (k + 1)).spent p → Matches (s.rcd k) p := by
      intro p h
      rcases (hsp p).1 h with h | h
      · exact g.spent p h
      · exact h.2
    refine ⟨?_, ?_, ?_, ?_⟩
    · intro p h n un
      obtain ⟨h1, h2⟩ := (hh p).1 h
      have : ¬ Q n := fun q => h2 ⟨n, q, un⟩
      rw [(hv n).2 this]; exact ((hh' p).1 h1).2.1 n un
    · intro p h n un
      have : ¬ Q n := fun q => hQs p ⟨n, q, un⟩ h
      rw [(hv n).2 this]; exact hsm p h n un
    · intro p q n hp hq up uq
      obtain ⟨_, m1, ns, nr⟩ := (hh' p).1 ((hh p).1 hp).1
      refine nr q hq ⟨fun e => ns (e ▸ hq), n, uq, up, ?_⟩
      rw [m1 n up, hsm q hq n uq]
    · intro p h
      rcases (hsp p).1 h with h | h
      · obtain ⟨e, a, b⟩ := g.real p h; exact ⟨e, by omega, b⟩
      · exact hsh p h.1

/-- Spent never changes. -/
theorem spent_stays (hc : Chain s) {p : N.Pay} {i : Nat} (h : (s.rcd i).spent p) :
    ∀ j, i ≤ j → j ≤ s.closed → (s.rcd j).spent p := by
  intro j hij
  induction hij with
  | refl => intro _; exact h
  | @step m _ ih =>
    intro hj
    obtain ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, hsp, _⟩ := hc.2 _ hj
    exact (hsp p).2 (Or.inl (ih (by omega)))

/-- Versions only grow. -/
theorem ver_grows (hc : Chain s) (n : N.Note) {i : Nat} :
    ∀ j, i ≤ j → j ≤ s.closed → (s.rcd i).ver n ≤ (s.rcd j).ver n := by
  intro j hij
  induction hij with
  | refl => intro _; exact Nat.le_refl _
  | @step m _ ih =>
    intro hj
    obtain ⟨_, _, _, _, _, Q, _, _, _, _, _, _, _, _, _, _, hv, _⟩ := hc.2 _ hj
    have := ih (by omega)
    show _ ≤ (s.rcd (m + 1)).ver n
    by_cases q : Q n
    · have := (hv n).1 q; omega
    · have := (hv n).2 q; omega

/-- `G` contains everybody against whom there is evidence G1, G2, G3; if `U` is false, G2 only where the record is there. -/
structure Covers (s : State N) (U : Prop) (G : N.Member → Prop) : Prop where
  g1 : ∀ e m x y, Voted s e m x → Voted s e m y → Rival x y → G m
  g2 : ∀ e m x y, (e ≤ s.closed ∨ U) → Voted s e m x → Voted s (e + 1) m y → Rival x y → ¬ (e ≤ s.closed ∧ Permits (s.rcd e) y) → G m
  g3 : ∀ e m c t r x, s.report e m c t r → Voted s e m x → ¬ c x → G m
  few : ∀ e, 3 * wt (N.L e) G ≤ total (N.L e)
variable {U : Prop} {G : N.Member → Prop}

/-- Theorem 1 (a) of the paper, given Theorem 1 (b) for all earlier records. `x` is the earlier payment. -/
theorem no_two_step (hg : Covers s U G) {k e : Nat} {x y : N.Pay} (hku : k ≤ s.closed ∨ U) (hke : k ≤ e)
    (hb : ∀ i, i < e → i ≤ s.closed → k ≤ i → Names (s.rcd i) x)
    (hx : FinalIn s k x) (hy : FinalIn s e y) (hr : Rival x y) : False := by
  obtain ⟨_, _, qx, _⟩ := hx
  obtain ⟨_, _, qy, hy⟩ := hy
  rcases Nat.lt_or_eq_of_le hke with hlt | heq
  · rcases hy with ⟨i, rfl, hi, hp, _⟩ | ⟨i, rfl, hi, hp, _, qy'⟩
    · exact names_blocks (hb i (by omega) hi (by omega)) hr hp
    · by_cases h : k ≤ i
      · exact names_blocks (hb i (by omega) hi h) hr hp
      · have : k = i + 1 := by omega
        subst this
        obtain ⟨m, v1, v2, ng⟩ := overlap (hg.few (i + 1)) qx qy'
        by_cases hok : i + 1 ≤ s.closed ∧ Permits (s.rcd (i + 1)) y
        · exact names_blocks (hb (i + 1) (by omega) hok.1 (by omega)) hr hok.2
        · exact ng (hg.g2 (i + 1) m x y hku v1 v2 hr hok)
  · subst heq
    obtain ⟨m, v1, v2, ng⟩ := overlap (hg.few k) qx qy
    exact ng (hg.g1 k m x y v1 v2 hr)

/-- A payment that a record permits is not touched by a freeing in the very next record. -/
theorem permitted_not_freed (hc : Chain s) {i e : Nat} {x : N.Pay} (hi : i + 1 ≤ s.closed)
    (hp : Permits (s.rcd i) x) (hft : N.fit i x) (he : i < e) (hl : e ≤ N.last x) : Matches (s.rcd (i + 1)) x := by
  obtain ⟨_, _, _, _, _, Q, _, _, _, _, _, _, _, _, _, _, hv, _, hf⟩ := hc.2 i hi
  intro n un
  have nq : ¬ Q n := by
    intro q
    rcases hf with hf | ⟨h, hf⟩
    · exact hf n q
    · have hle : h ≤ i := by have := hf.1; omega
      exact quarrel_not_permitted hf q un hle (Nat.le_refl _) he hl ⟨hp, hft⟩
  rw [(hv n).2 nq]; exact hp.1 n un

/-- Theorem 1 (b): every record from the epoch on names a final payment, until its notes are freed. -/
theorem named (hc : Chain s) (hg : Covers s U G) :
    ∀ j, j ≤ s.closed → ∀ x e, e ≤ j → FinalIn s e x → Names (s.rcd j) x := by
  intro j
  induction j using Nat.strongRecOn with
  | ind j ih =>
    intro hj x e hej hx
    -- no rival of x is spent in record j
    have hno : ∀ q, (s.rcd j).spent q → ¬ Rival q x := by
      intro q hq hr
      obtain ⟨e', he', hf⟩ := (good hc j hj).real q hq
      rcases Nat.le_total e e' with h | h
      · exact no_two_step hg (Or.inl (by omega)) h (fun i a b c => ih i (by omega) b x e c hx) hx hf hr.symm
      · exact no_two_step hg (Or.inl (by omega)) h (fun i a b c => ih i (by omega) b q e' c hf) hf hx hr
    cases j with
    | zero =>
      obtain ⟨_, _, _, ⟨k, h, _⟩ | ⟨k, h, _⟩⟩ := hx <;> omega
    | succ i =>
      obtain ⟨inc, cont, tm, rl, shown, Q, held', hin, qi, _, _, hsh, _, hsp, hh', hh, hv, hQs, hf⟩ := hc.2 i hj
      -- once x is among the held ones before the freeing, it stays held or all its notes are freed
      have key : held' x → (∀ n, Q n → N.uses x n → (s.rcd i).held x) → Names (s.rcd (i + 1)) x := by
        intro h1 h2
        by_cases t : Touches Q x
        · obtain ⟨n, qn, un⟩ := t
          rcases hf with hf | ⟨h, hf⟩
          · exact absurd qn (hf n)
          · obtain ⟨hhi, _, _, hcl, hsame, _, _⟩ := hf
            have hx' := ((hsame i (by omega) (Nat.le_refl _)).2 x ⟨n, qn, un⟩).1 (h2 n qn un)
            refine Or.inr (Or.inr fun n' un' => ?_)
            have := (hv n').1 (hcl x n n' hx' un qn un')
            have := ((hh' x).1 h1).2.1 n' un'
            omega
        · exact Or.inr (Or.inl ((hh x).2 ⟨h1, t⟩))
      by_cases hs : (s.rcd (i + 1)).spent x
      · exact Or.inl hs
      · by_cases he : e ≤ i
        · rcases ih i (by omega) (by omega) x e he hx with h | h | h
          · exact Or.inl ((hsp x).2 (Or.inl h))
          · exact key ((hh' x).2 ⟨Or.inl h, (good hc i (by omega)).held x h, hs, hno⟩) (fun _ _ _ => h)
          · refine Or.inr (Or.inr fun n un => ?_)
            have := h n un
            have := ver_grows hc n (i + 1) (Nat.le_succ i) hj
            omega
        · have : e = i + 1 := by omega
          subst this
          obtain ⟨hsound, hl, qx, hx⟩ := hx
          have hch : Chance s i x := by
            refine ⟨hsound, hl, ?_⟩
            rcases hx with ⟨k, h, _, hp, hft⟩ | ⟨k, h, _, hp, hft, _⟩
            · have : k = i := by omega
              subst this; exact Or.inl ⟨hp, hft⟩
            · exact Or.inr ⟨k, by omega, hp, hft⟩
          have hm : Matches (s.rcd i) x := by
            rcases hx with ⟨k, h, _, hp, _⟩ | ⟨k, h, hk, hp, hft, _⟩
            · have : k = i := by omega
              subst this; exact hp.1
            · have : i = k + 1 := by omega
              subst this; exact permitted_not_freed hc (by omega) hp hft (by omega) hl
          obtain ⟨m, v, im, ng⟩ := overlap (hg.few (i + 1)) qx qi
          have hcm : cont m x := Classical.byContradiction fun h =>
            ng (hg.g3 (i + 1) m (cont m) (tm m) (rl m) x (hin m im).1 v h)
          have h1 : held' x := (hh' x).2 ⟨Or.inr ⟨hch, m, im, hcm⟩, hm, hs, hno⟩
          refine key h1 (fun n qn un => ?_)
          rcases hf with hf | ⟨h, hf⟩
          · exact absurd qn (hf n)
          · exact (hf.2.2.2.2.2.1 x ⟨n, qn, un⟩).1 h1

/-- Theorem 1 (a), from the history alone. Without `U` the record of the earlier of the two epochs has to be there. -/
theorem no_two (hc : Chain s) (hg : Covers s U G) {x y : N.Pay} {k e : Nat}
    (hx : FinalIn s k x) (hy : FinalIn s e y) (hu : min k e ≤ s.closed ∨ U) : ¬ Rival x y := by
  intro hr
  rcases Nat.le_total k e with h | h
  · rw [Nat.min_eq_left h] at hu
    exact no_two_step hg hu h (fun i _ b c => named hc hg i b x k c hx) hx hy hr
  · rw [Nat.min_eq_right h] at hu
    exact no_two_step hg hu h (fun i _ b c => named hc hg i b y e c hy) hy hx hr.symm

end Vote
