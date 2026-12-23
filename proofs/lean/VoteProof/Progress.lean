import VoteProof.Main
/-! Theorem 2: nobody can stop an honest owner. From EVERY state that can come about, whatever the crooked did before,
the honest members who are awake finish his payment by themselves: no record, no block, no leader, no passing of time.
Assumed: the awake honest members are a quorum of the two lists in question (crooked and silent ones together hold less
than a third), the owner signed no rival, the payment has not run out, its inputs are paid. -/

namespace Vote
open Classical
variable {N : Net} {s : State N}

theorem wt_mono_on {M : Type} {l : List (M × Nat)} {P Q : M → Prop} (h : ∀ m, m ∈ l.map Prod.fst → P m → Q m) : wt l P ≤ wt l Q := by
  induction l with
  | nil => simp [wt]
  | cons a l ih =>
    obtain ⟨m, w⟩ := a
    have ih := ih fun m' h' => h m' (by simp at h' ⊢; exact Or.inr h')
    simp only [wt]
    by_cases hp : P m
    · have := h m (by simp) hp
      simp only [hp, this, if_true]; omega
    · by_cases hq : Q m <;> simp only [hp, hq, if_true, if_false] <;> omega

theorem Quorum.mono_on {M : Type} {l : List (M × Nat)} {P Q : M → Prop} (h : ∀ m, m ∈ l.map Prod.fst → P m → Q m)
    (q : Quorum l P) : Quorum l Q := by
  have := wt_mono_on h
  unfold Quorum at *; omega

/-- The owner signed this payment and nothing else for its notes in these versions. -/
def Alone (x : N.Pay) : Prop := N.sound x ∧ ∀ y, Rival y x → ¬ N.sound y

/-- A record that shows the notes in the right version permits the payment, unless it is spent already. -/
theorem alone_permitted (i : Inv s) {x : N.Pay} (ha : Alone x) (hf : ¬ Final s x) {j : Nat} (hj : j ≤ s.closed)
    (hm : Matches (s.rcd j) x) : Permits (s.rcd j) x := by
  have g := good i.chain j hj
  refine ⟨hm, fun q n ux h => ?_, fun q n ux uq h => ?_⟩
  · apply Classical.byContradiction
    intro ne
    obtain ⟨uq, v⟩ := g.held q n h
    exact ha.2 q ⟨ne, n, uq, ux, v.trans (hm n ux).symm⟩ (i.heldSound j q n hj h)
  · obtain ⟨e, _, f⟩ := g.real q h
    by_cases e' : q = x
    · subst e'; exact hf ⟨e, f⟩
    · exact ha.2 q ⟨e', n, uq, ux, (g.spent q h n uq).trans (hm n ux).symm⟩ f.1

/-- A note signed once is never frozen: every later record permits the payment too, as long as it has not run out. -/
theorem never_frozen (i : Inv s) {x : N.Pay} (ha : Alone x) (hf : ¬ Final s x) {k : Nat} (hm : Matches (s.rcd k) x)
    (hfit : ∀ j, k ≤ j → j ≤ s.closed → N.fit j x) : ∀ j, k ≤ j → j ≤ s.closed → j ≤ N.last x → Permits (s.rcd j) x := by
  intro j h
  induction h with
  | refl => intro hj _; exact alone_permitted i ha hf hj hm
  | @step j hkj ih =>
    intro hj hl
    have hl : j + 1 ≤ N.last x := hl
    have p := ih (by have : j + 1 ≤ s.closed := hj; omega) (by omega)
    exact alone_permitted i ha hf hj (permitted_not_freed i.chain hj p (hfit j hkj (Nat.le_of_succ_le hj)) (Nat.lt_succ_self j) hl)

/-- `t` differs from `s` only in echoes of `x` and reports by members of `up`, and in how far members of `up` have gone on. -/
structure Only (up : N.Member → Prop) (x : N.Pay) (s t : State N) : Prop where
  steps : Steps s t
  now : t.now = s.now
  closed : t.closed = s.closed
  rcd : t.rcd = s.rcd
  report : ∀ e m c a r, t.report e m c a r → s.report e m c a r ∨ up m
  accepted : t.accepted = s.accepted
  kept : t.kept = s.kept
  vote : ∀ e m p a, t.vote e m p a → s.vote e m p a ∨ (up m ∧ p = x)
  cur : ∀ m, ¬ up m → t.cur m = s.cur m

theorem Only.refl {up : N.Member → Prop} {x} (s : State N) : Only up x s s :=
  ⟨.refl s, rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, rfl, rfl, fun _ _ _ _ h => Or.inl h, fun _ _ => rfl⟩

theorem Only.trans {up : N.Member → Prop} {x} {a b c : State N} (h : Only up x a b) (g : Only up x b c) : Only up x a c where
  steps := h.steps.trans g.steps
  now := g.now.trans h.now
  closed := g.closed.trans h.closed
  rcd := g.rcd.trans h.rcd
  report := fun e m c a r v => (g.report e m c a r v).elim (h.report e m c a r) Or.inr
  accepted := g.accepted.trans h.accepted
  kept := g.kept.trans h.kept
  vote := fun e m p a v => (g.vote e m p a v).elim (h.vote e m p a) Or.inr
  cur := fun m u => (g.cur m u).trans (h.cur m u)

variable {up : N.Member → Prop} {x : N.Pay}

theorem go_on {m : N.Member} (um : up m) (hb : ¬ N.bad m) : ∀ d (s : State N) e, s.cur m + d = e → e ≤ s.closed + 2 →
    ∃ t, Only up x s t ∧ t.cur m = e ∧ t.vote = s.vote ∧ ∀ m', m' ≠ m → t.cur m' = s.cur m' := by
  intro d
  induction d with
  | zero => intro s e h _; exact ⟨s, .refl s, h, rfl, fun _ _ => rfl⟩
  | succ d ih =>
    intro s e h h'
    have cu : ∀ m', ¬ up m' → bump s m m' = s.cur m' := fun m' u => by
      have : m' ≠ m := fun e => u (e ▸ um)
      simp [bump, this]
    by_cases hk : s.cur m ≤ s.closed
    · obtain ⟨t, o, c, v, w⟩ := ih { s with cur := bump s m } e (by simp [bump]; omega) h'
      refine ⟨t, Only.trans ⟨.step (.refl s) (.skip s m hb hk), rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, rfl, rfl, fun _ _ _ _ h => Or.inl h, cu⟩ o, c, v, ?_⟩
      intro m' u; rw [w m' u]; simp [bump, u]
    · have st := Step.report s m s.now hb (by omega) ⟨Nat.le_add_right _ _, Nat.le_add_right _ _⟩
      obtain ⟨t, o, c, v, w⟩ := ih { s with report := fun e' m' c' t' r' => s.report e' m' c' t' r' ∨ (e' = s.cur m ∧ m' = m ∧ c' = (fun p => Voted s (s.cur m) m p) ∧ t' = s.now ∧ r' = s.now), cur := bump s m } e (by show bump s m m + d = e; simp only [bump, if_true]; omega) h'
      refine ⟨t, Only.trans ⟨.step (.refl s) st, rfl, rfl, rfl, fun _ _ _ _ _ h => h.elim Or.inl (fun h => Or.inr (h.2.1 ▸ um)), rfl, rfl, fun _ _ _ _ h => Or.inl h, cu⟩ o, c, v, ?_⟩
      intro m' u; rw [w m' u]; simp [bump, u]

/-- All members of a list who are awake echo `x` in epoch `e`. -/
theorem all_echo (hup : ∀ m, up m → ¬ N.bad m) (ha : Alone x) {e : Nat} (hl : e ≤ N.last x) :
    ∀ (ms : List N.Member) (s : State N), Reach s → e ≤ s.closed + 2 → (∀ m, up m → s.cur m ≤ e) →
      (∀ n, N.uses x n → N.born n ∨ ∃ q, N.outs q n ∧ (Final s q ∨ ∃ j, j ≤ s.closed ∧ (s.rcd j).spent q)) →
      ∃ t, Only up x s t ∧ (∀ m, up m → t.cur m ≤ e) ∧ ∀ m, m ∈ ms → up m → t.vote e m x s.now := by
  intro ms
  induction ms with
  | nil => intro s _ _ hc _; exact ⟨s, .refl s, hc, fun m h => by simp at h⟩
  | cons m ms ih =>
    intro s r he hc hin
    by_cases um : up m
    · have hb := hup m um
      obtain ⟨t, o, c, v, w⟩ := go_on (x := x) um hb (e - s.cur m) s e (by have := hc m um; omega) he
      have rt : Reach t := Steps.trans r o.steps
      have i := inv rt
      have none : ∀ k q, Voted t k m q → ¬ Rival q x := fun k q h h' => by
        obtain ⟨b, h⟩ := i.voted hb h
        exact ha.2 q h' (i.voteCur k m q b hb h).2.2
      let u : State N := { t with vote := fun e' m' p' t' => t.vote e' m' p' t' ∨ (e' = t.cur m ∧ m' = m ∧ p' = x ∧ t' = t.now) }
      have st : Step t u := .vote t m x t.now hb ha.1 (by omega) ⟨Nat.le_add_right _ _, Nat.le_add_right _ _⟩
        (none _) (fun q k _ h h' => absurd h' (none k q h)) (fun n un => by
          rcases hin n un with h | ⟨q, a, h⟩
          · exact Or.inl h
          · refine Or.inr ⟨q, a, ?_⟩
            rcases h with h | h
            · exact Or.inl (h.ext (steps_ext o.steps))
            · rw [o.closed, o.rcd]; exact Or.inr h)
      have o2 : Only up x t u := ⟨.step (.refl t) st, rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, rfl, rfl,
        fun _ _ _ _ h => h.elim Or.inl (fun h => Or.inr ⟨h.2.1 ▸ um, h.2.2.1⟩), fun _ _ => rfl⟩
      have o3 := o.trans o2
      have cu : ∀ m', up m' → u.cur m' ≤ e := by
        intro m' h
        show t.cur m' ≤ e
        by_cases h' : m' = m
        · subst h'; omega
        · rw [w m' h']; exact hc m' h
      obtain ⟨z, o4, cz, vz⟩ := ih u (Steps.trans r o3.steps) (by rw [o3.closed]; exact he) cu (fun n un => by
        rcases hin n un with h | ⟨q, a, h⟩
        · exact Or.inl h
        · refine Or.inr ⟨q, a, ?_⟩
          rcases h with h | h
          · exact Or.inl (h.ext (steps_ext o3.steps))
          · rw [o3.closed, o3.rcd]; exact Or.inr h)
      refine ⟨z, o3.trans o4, cz, fun m' h h' => ?_⟩
      rcases List.mem_cons.1 h with h | h
      · subst h
        exact (steps_ext o4.steps).vote _ _ _ _ (Or.inr ⟨c.symm, rfl, rfl, o.now.symm⟩)
      · have := vz m' h h'; rw [o3.now] at this; exact this
    · obtain ⟨t, o, c, v⟩ := ih s r he hc hin
      refine ⟨t, o, c, fun m' h h' => ?_⟩
      rcases List.mem_cons.1 h with h | h
      · subst h; exact absurd h' um
      · exact v m' h h'

/-- **An honest payment can always be finished.** From every reachable state, by echoes of the awake honest members alone, at the
same moment and with the records that are there; and then a payee can accept it. -/
theorem honest_payment_gets_final (r : Reach s) (hup : ∀ m, up m → ¬ N.bad m)
    (q1 : Quorum (N.L (s.closed + 1)) up) (q2 : Quorum (N.L (s.closed + 2)) up)
    (ha : Alone x) (hl : s.closed + 2 ≤ N.last x)
    {k : Nat} (hk : k ≤ s.closed) (hm : Matches (s.rcd k) x)
    (hfitAll : ∀ j, k ≤ j → j ≤ s.closed → N.fit j x)
    (hin : ∀ n, N.uses x n → N.born n ∨ ∃ q, N.outs q n ∧ (Final s q ∨ ∃ j, j ≤ s.closed ∧ (s.rcd j).spent q)) :
    Final s x ∨ ∃ t u e, Only up x s t ∧ Step t u ∧ FinalIn t e x ∧ u.accepted x e s.now := by
  by_cases hf : Final s x
  · exact Or.inl hf
  · right
    have i := inv r
    have hfit := hfitAll s.closed hk (Nat.le_refl _)
    have hp := never_frozen i ha hf hm hfitAll s.closed hk (Nat.le_refl _) (by omega)
    have fin : ∀ e, s.closed + 1 ≤ e → e ≤ s.closed + 2 → (∀ m, up m → s.cur m ≤ e) →
        ∃ t u, Only up x s t ∧ Step t u ∧ FinalIn t e x ∧ u.accepted x e s.now := by
      intro e h1 h2 hc
      obtain ⟨t, o, _, v⟩ := all_echo hup ha (by omega)
        ((N.L (s.closed + 1)).map Prod.fst ++ (N.L (s.closed + 2)).map Prod.fst) s r h2 hc hin
      have cnt : Count t (fun m => ∃ a, t.vote e m x a ∧ Near a s.now N.D) e x := by
        have near : ∀ m, m ∈ (N.L (s.closed + 1)).map Prod.fst ++ (N.L (s.closed + 2)).map Prod.fst → up m →
            ∃ a, t.vote e m x a ∧ Near a s.now N.D :=
          fun m h h' => ⟨_, v m h h', Nat.le_add_right _ _, Nat.le_add_right _ _⟩
        have w1 := q1.mono_on (Q := fun m => ∃ a, t.vote e m x a ∧ Near a s.now N.D)
          fun m h => near m (List.mem_append.2 (Or.inl h))
        have w2 := q2.mono_on (Q := fun m => ∃ a, t.vote e m x a ∧ Near a s.now N.D)
          fun m h => near m (List.mem_append.2 (Or.inr h))
        rcases Nat.lt_or_eq_of_le h2 with h | h
        · have : e = s.closed + 1 := by omega
          subst this
          exact ⟨ha.1, by omega, w1, Or.inl ⟨s.closed, rfl, by rw [o.closed]; exact Nat.le_refl _, by rw [o.rcd]; exact hp, hfit⟩⟩
        · subst h
          exact ⟨ha.1, hl, w2, Or.inr ⟨s.closed, rfl, by rw [o.closed]; exact Nat.le_refl _, by rw [o.rcd]; exact hp, hfit, w1⟩⟩
      refine ⟨t, _, o, .accept t x e s.now (by rw [o.now]; exact ⟨Nat.le_add_right _ _, Nat.le_add_right _ _⟩) cnt, ?_, Or.inr ⟨rfl, rfl, o.now.symm⟩⟩
      exact Count.ext (Ext.refl t) (fun m h => by obtain ⟨a, h, _⟩ := h; exact Or.inl ⟨a, h⟩) cnt
    by_cases h : ∀ m, up m → s.cur m ≤ s.closed + 1
    · obtain ⟨t, u, z⟩ := fin (s.closed + 1) (Nat.le_refl _) (Nat.le_succ _) h
      exact ⟨t, u, _, z⟩
    · obtain ⟨t, u, z⟩ := fin (s.closed + 2) (Nat.le_succ _) (Nat.le_refl _) fun m h => i.curTop m (hup m h)
      exact ⟨t, u, _, z⟩

end Vote
