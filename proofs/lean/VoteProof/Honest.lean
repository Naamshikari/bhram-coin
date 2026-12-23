import VoteProof.Safety
/-! From the steps to the history: what is true in every state that can come about. -/

namespace Vote
open Classical
variable {N : Net}

/-- `t` is a later state than `s`. -/
structure Ext (s t : State N) : Prop where
  now : s.now ≤ t.now
  vote : ∀ e m p a, s.vote e m p a → t.vote e m p a
  report : ∀ e m c a r, s.report e m c a r → t.report e m c a r
  closed : s.closed ≤ t.closed
  rcd : ∀ j, j ≤ s.closed → t.rcd j = s.rcd j
  made : ∀ j, j ≤ s.closed → t.made j = s.made j
  clock : ∀ j, j ≤ s.closed → t.clock j = s.clock j
  kept : ∀ p e a, t.kept p e a → s.kept p e a ∨ s.now ≤ a

theorem Ext.refl (s : State N) : Ext s s :=
  ⟨Nat.le_refl _, fun _ _ _ _ h => h, fun _ _ _ _ _ h => h, Nat.le_refl _, fun _ _ => rfl, fun _ _ => rfl,
   fun _ _ => rfl, fun _ _ _ h => Or.inl h⟩

theorem Ext.trans {a b c : State N} (h : Ext a b) (g : Ext b c) : Ext a c where
  now := Nat.le_trans h.now g.now
  vote := fun _ _ _ _ x => g.vote _ _ _ _ (h.vote _ _ _ _ x)
  report := fun _ _ _ _ _ x => g.report _ _ _ _ _ (h.report _ _ _ _ _ x)
  closed := Nat.le_trans h.closed g.closed
  rcd := fun j x => (g.rcd j (Nat.le_trans x h.closed)).trans (h.rcd j x)
  made := fun j x => (g.made j (Nat.le_trans x h.closed)).trans (h.made j x)
  clock := fun j x => (g.clock j (Nat.le_trans x h.closed)).trans (h.clock j x)
  kept := fun p e a x => by
    rcases g.kept p e a x with y | y
    · exact h.kept p e a y
    · exact Or.inr (Nat.le_trans h.now y)

theorem step_ext {s t : State N} (h : Step s t) : Ext s t := by
  cases h with
  | tick t h => exact { Ext.refl s with now := h }
  | vote m p t => exact { Ext.refl s with vote := fun _ _ _ _ h => Or.inl h }
  | report m t => exact { Ext.refl s with report := fun _ _ _ _ _ h => Or.inl h }
  | skip m => exact { Ext.refl s with }
  | badVote m e p t => exact { Ext.refl s with vote := fun _ _ _ _ h => Or.inl h }
  | badReport m e c t => exact { Ext.refl s with report := fun _ _ _ _ _ h => Or.inl h }
  | close r T _ =>
    exact { Ext.refl s with
      closed := Nat.le_succ _
      rcd := fun j h => if_neg (by omega)
      made := fun j h => if_neg (by omega)
      clock := fun j h => if_neg (by omega) }
  | accept p e u => exact { Ext.refl s with }
  | keep p e =>
    exact { Ext.refl s with
      kept := fun p e a h => by
        rcases h with h | ⟨_, _, h⟩
        · exact Or.inl h
        · exact Or.inr (Nat.le_of_eq h.symm) }

theorem steps_ext {s t : State N} (h : Steps s t) : Ext s t := by
  induction h with
  | refl => exact Ext.refl _
  | step _ h ih => exact ih.trans (step_ext h)

theorem Voted.ext {s t : State N} (h : Ext s t) {e m p} (v : Voted s e m p) : Voted t e m p := by
  rcases v with ⟨a, v⟩ | ⟨c, a, r, v, w⟩
  · exact Or.inl ⟨a, h.vote _ _ _ _ v⟩
  · exact Or.inr ⟨c, a, r, h.report _ _ _ _ _ v, w⟩

theorem Count.ext {s t : State N} (h : Ext s t) {V V' : N.Member → Prop} (hv : ∀ m, V m → V' m) {e p}
    (c : Count s V e p) : Count t V' e p := by
  obtain ⟨z, a, b, c⟩ := c
  refine ⟨z, a, b.mono hv, ?_⟩
  rcases c with ⟨k, e1, k1, p1, f1⟩ | ⟨k, e1, k1, p1, f1, q1⟩
  · exact Or.inl ⟨k, e1, Nat.le_trans k1 h.closed, by rw [h.rcd k k1]; exact p1, f1⟩
  · exact Or.inr ⟨k, e1, Nat.le_trans k1 h.closed, by rw [h.rcd k k1]; exact p1, f1, q1.mono hv⟩

/-- A count that exists goes on to exist, whatever happens later. -/
theorem FinalIn.ext {s t : State N} (h : Ext s t) {e p} (f : FinalIn s e p) : FinalIn t e p :=
  Count.ext h (fun _ v => v.ext h) f

theorem Final.ext {s t : State N} (h : Ext s t) {p} (f : Final s p) : Final t p := by
  obtain ⟨e, f⟩ := f; exact ⟨e, f.ext h⟩

theorem FreeOK.ext {s t : State N} (h : Ext s t) {i k T Q held'} (hk : k ≤ s.closed)
    (f : FreeOK s i k T Q held') : FreeOK t i k T Q held' := by
  obtain ⟨a, b, c, d, e, g, w, z⟩ := f
  refine ⟨a, b, ?_, ?_, ?_, ?_, ?_, z⟩
  · rw [h.rcd i (by omega)]; exact c
  · rw [h.rcd i (by omega)]; exact d
  · intro j h1 h2; rw [h.rcd i (by omega), h.rcd j (by omega)]; exact e j h1 h2
  · rw [h.rcd k hk]; exact g
  · rw [h.clock _ (by omega)]; exact w

theorem Chance.ext {s t : State N} (h : Ext s t) {k p} (hk : k ≤ s.closed) : Chance t k p ↔ Chance s k p := by
  unfold Chance
  rw [h.rcd k hk]
  constructor
  · rintro ⟨z, a, b | ⟨i, e, b⟩⟩
    · exact ⟨z, a, Or.inl b⟩
    · exact ⟨z, a, Or.inr ⟨i, e, by rw [← h.rcd i (by omega)]; exact b⟩⟩
  · rintro ⟨z, a, b | ⟨i, e, b⟩⟩
    · exact ⟨z, a, Or.inl b⟩
    · exact ⟨z, a, Or.inr ⟨i, e, by rw [h.rcd i (by omega)]; exact b⟩⟩

/-- A record that was correct when it was made stays correct. -/
theorem Made.ext {s t : State N} (h : Ext s t) {k r T F} (hk : k ≤ s.closed) (hF : F ≤ s.now)
    (m : Made s k r T F) : Made t k r T F := by
  obtain ⟨inc, cont, tm, rl, shown, Q, held', m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12⟩ := m
  refine ⟨inc, cont, tm, rl, shown, Q, held', ?_, m2, m3, by rw [h.clock k hk]; exact m4, ?_, ?_, ?_, ?_, m9, ?_, m11, ?_⟩
  · exact fun m i => ⟨h.report _ _ _ _ _ (m1 m i).1, (m1 m i).2⟩
  · intro p x; obtain ⟨e, a, b⟩ := m5 p x; exact ⟨e, a, b.ext h⟩
  · intro p e a x y z
    have z : ∃ j, e ≤ j ∧ j ≤ k ∧ Quarrelled s j p ∧ s.made j + N.S < F := by
      obtain ⟨j, j1, j2, j3, j4⟩ := z
      refine ⟨j, j1, j2, ?_, by rw [← h.made j (by omega)]; exact j4⟩
      unfold Quarrelled at j3 ⊢; rw [← h.rcd j (by omega)]; exact j3
    rcases h.kept p e a x with x | x
    · exact m6 p e a x y z
    · omega
  · rw [h.rcd k hk]; exact m7
  · intro p; rw [h.rcd k hk, Chance.ext h hk]; exact m8 p
  · rw [h.rcd k hk]; exact m10
  · rcases m12 with a | ⟨i, a⟩
    · exact Or.inl a
    · exact Or.inr ⟨i, a.ext h hk⟩

/-- The input of a payment is real: made by a block, or by a final payment whose own inputs are real. -/
inductive Real (s : State N) : N.Note → Prop
  | born {n} : N.born n → Real s n
  | paid {q n} : Final s q → (∀ n', N.uses q n' → Real s n') → N.outs q n → Real s n

theorem Real.ext {s t : State N} (h : Ext s t) {n} (r : Real s n) : Real t n := by
  induction r with
  | born b => exact .born b
  | paid f _ o ih => exact .paid (f.ext h) ih o

/-- What is true in every reachable state. The first part needs no assumption about bonds. -/
structure Inv (s : State N) : Prop where
  chain : Chain s
  clock0 : s.clock 0 = 0
  curTop : ∀ m, ¬ N.bad m → s.cur m ≤ s.closed + 2
  heldSound : ∀ j p, j ≤ s.closed → (s.rcd j).held p → N.sound p
  madeNow : ∀ j, j ≤ s.closed → s.made j ≤ s.now
  madeGrows : ∀ j, j < s.closed → s.made j ≤ s.made (j + 1)
  repNow : ∀ e m c a r, s.report e m c a r → r ≤ s.now
  voteCur : ∀ e m p a, ¬ N.bad m → s.vote e m p a → e ≤ s.cur m ∧ a ≤ s.now + N.c ∧ N.sound p
  repCur : ∀ e m c a r, ¬ N.bad m → s.report e m c a r →
    e < s.cur m ∧ Near a r N.c ∧ (∀ p, c p ↔ ∃ b, s.vote e m p b) ∧ (∀ p b, s.vote e m p b → b ≤ r + N.c) ∧
    ∀ j, j + 1 = e → j ≤ s.closed ∧ s.made j ≤ r
  one : ∀ e m x y, ¬ N.bad m → Voted s e m x → Voted s e m y → ¬ Rival x y
  next : ∀ e m x y, ¬ N.bad m → Voted s e m x → Voted s (e + 1) m y → Rival x y → e ≤ s.closed ∧ Permits (s.rcd e) y
  keep : ∀ p e a, s.kept p e a → FinalIn s e p
  acc : ∀ p e a, s.accepted p e a → FinalIn s e p ∧ ∃ V u, Near u a N.c ∧ Quorum (N.L e) V ∧
    ∀ m, V m → ∃ b, s.vote e m p b ∧ Near b u N.D

theorem Inv.voted {s : State N} (i : Inv s) {e m p} (h : ¬ N.bad m) (v : Voted s e m p) : ∃ b, s.vote e m p b := by
  rcases v with v | ⟨c, a, r, v, w⟩
  · exact v
  · exact ((i.repCur e m c a r h v).2.2.1 p).1 w

theorem inv_start : Inv (start N) where
  chain := ⟨rfl, fun k h => absurd h (Nat.not_lt_zero _)⟩
  clock0 := rfl
  curTop := fun _ _ => by simp [start]
  heldSound := fun _ _ _ h => h.elim
  madeNow := fun _ _ => Nat.le_refl _
  madeGrows := fun _ h => absurd h (Nat.not_lt_zero _)
  repNow := fun _ _ _ _ _ h => h.elim
  voteCur := fun _ _ _ _ _ h => h.elim
  repCur := fun _ _ _ _ _ _ h => h.elim
  one := fun e m x y _ h => by rcases h with ⟨_, h⟩ | ⟨_, _, _, h, _⟩ <;> exact h.elim
  next := fun e m x y _ h => by rcases h with ⟨_, h⟩ | ⟨_, _, _, h, _⟩ <;> exact h.elim
  keep := fun _ _ _ h => h.elim
  acc := fun _ _ _ h => h.elim

theorem Chain.ext {s t : State N} (h : Ext s t) (hm : ∀ j, j ≤ s.closed → s.made j ≤ s.now) (c : Chain s)
    (e : t.closed = s.closed) : Chain t := by
  refine ⟨by rw [h.rcd 0 (Nat.zero_le _)]; exact c.1, fun k hk => ?_⟩
  rw [e] at hk
  rw [h.rcd _ hk, h.clock _ hk, h.made _ hk]
  exact (c.2 k hk).ext h (Nat.le_of_lt hk) (hm _ hk)

theorem inv_step {s t : State N} (i : Inv s) (st : Step s t) : Inv t := by
  have x := step_ext st
  have accx : ∀ p e a, s.accepted p e a → FinalIn t e p ∧ ∃ V u, Near u a N.c ∧ Quorum (N.L e) V ∧
      ∀ m, V m → ∃ b, t.vote e m p b ∧ Near b u N.D := by
    intro p e a h
    obtain ⟨f, V, u, n, q, v⟩ := i.acc p e a h
    exact ⟨f.ext x, V, u, n, q, fun m w => by obtain ⟨b, c, d⟩ := v m w; exact ⟨b, x.vote _ _ _ _ c, d⟩⟩
  cases st with
  | tick t h =>
    exact { i with
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := i.curTop
      heldSound := i.heldSound
      madeNow := fun j hj => Nat.le_trans (i.madeNow j hj) h
      repNow := fun e m c a r hr => Nat.le_trans (i.repNow e m c a r hr) h
      voteCur := fun e m p a hb hv => by
        obtain ⟨a1, a2, a3⟩ := i.voteCur e m p a hb hv
        exact ⟨a1, by show a ≤ t + N.c; omega, a3⟩
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | vote m p t hb hs hl ht m1 m2 _ =>
    -- what the honest member had signed before, seen from the new state
    have back : ∀ e m' q, ¬ N.bad m' → Voted { s with vote := fun e' m' p' t' => s.vote e' m' p' t' ∨ (e' = s.cur m ∧ m' = m ∧ p' = p ∧ t' = t) } e m' q → Voted s e m' q ∨ (e = s.cur m ∧ m' = m ∧ q = p) := by
      intro e m' q _ v
      rcases v with ⟨a, v | ⟨a1, a2, a3, _⟩⟩ | ⟨c, a, r, v, w⟩
      · exact Or.inl (Or.inl ⟨a, v⟩)
      · exact Or.inr ⟨a1, a2, a3⟩
      · exact Or.inl (Or.inr ⟨c, a, r, v, w⟩)
    have cur : ∀ e q, Voted s e m q → e ≤ s.cur m := by
      intro e q v; obtain ⟨b, v⟩ := i.voted hb v; exact (i.voteCur e m q b hb v).1
    exact {
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := i.curTop
      heldSound := i.heldSound
      madeNow := i.madeNow
      madeGrows := i.madeGrows
      repNow := i.repNow
      voteCur := fun e m' q a hb' v => by
        rcases v with v | ⟨rfl, rfl, rfl, rfl⟩
        · exact i.voteCur e m' q a hb' v
        · exact ⟨Nat.le_refl _, ht.1, hs⟩
      repCur := fun e m' c a r hb' hr => by
        obtain ⟨a1, a2, a3, a4, a5⟩ := i.repCur e m' c a r hb' hr
        have old : ∀ q b, (s.vote e m' q b ∨ (e = s.cur m ∧ m' = m ∧ q = p ∧ b = t)) → s.vote e m' q b := by
          rintro q b (v | ⟨b1, b2, _, _⟩)
          · exact v
          · subst b2; omega
        refine ⟨a1, a2, fun q => ⟨fun h => ?_, fun ⟨b, h⟩ => (a3 q).2 ⟨b, old q b h⟩⟩, fun q b h => a4 q b (old q b h), a5⟩
        obtain ⟨b, h⟩ := (a3 q).1 h
        exact ⟨b, Or.inl h⟩
      one := fun e m' y z hb' v w => by
        rcases back e m' y hb' v with v' | ⟨v1, v2, v3⟩ <;> rcases back e m' z hb' w with w' | ⟨w1, w2, w3⟩
        · exact i.one e m' y z hb' v' w'
        · subst w1; subst w2; subst w3; exact m1 y v'
        · subst v1; subst v2; subst v3; exact fun h => m1 z w' h.symm
        · subst v3; subst w3; exact fun h => h.1 rfl
      next := fun e m' y z hb' v w hr => by
        rcases back e m' y hb' v with v' | ⟨v1, v2, v3⟩ <;> rcases back (e + 1) m' z hb' w with w' | ⟨w1, w2, w3⟩
        · exact i.next e m' y z hb' v' w' hr
        · subst w2; subst w3; exact m2 y e w1.symm v' hr
        · subst v2; have := cur _ _ w'; omega
        · omega
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | report m t hb hc ht =>
    have back : ∀ e m' q, ¬ N.bad m' → Voted { s with report := fun e' m' c' t' r' => s.report e' m' c' t' r' ∨ (e' = s.cur m ∧ m' = m ∧ c' = (fun p => Voted s (s.cur m) m p) ∧ t' = t ∧ r' = s.now) } e m' q → Voted s e m' q := by
      intro e m' q _ v
      rcases v with ⟨a, v⟩ | ⟨c, a, r, v | ⟨a1, a2, a3, _, _⟩, w⟩
      · exact Or.inl ⟨a, v⟩
      · exact Or.inr ⟨c, a, r, v, w⟩
      · subst a1; subst a2; subst a3; exact w
    have grow : ∀ m', s.cur m' ≤ bump s m m' := by
      intro m'; by_cases h : m' = m
      · subst h; simp [bump]
      · simp [bump, h]
    exact {
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := fun m' hb' => by
        by_cases h : m' = m
        · subst h; simp [bump]; omega
        · simp [bump, h]; exact i.curTop m' hb'
      heldSound := i.heldSound
      madeNow := i.madeNow
      madeGrows := i.madeGrows
      repNow := fun e m' c a r hr => by
        rcases hr with hr | ⟨_, _, _, _, rfl⟩
        · exact i.repNow e m' c a r hr
        · exact Nat.le_refl _
      voteCur := fun e m' q a hb' v => by
        obtain ⟨a1, a2⟩ := i.voteCur e m' q a hb' v
        exact ⟨Nat.le_trans a1 (grow m'), a2⟩
      repCur := fun e m' c a r hb' hr => by
        rcases hr with hr | ⟨rfl, rfl, rfl, rfl, rfl⟩
        · obtain ⟨a1, a2⟩ := i.repCur e m' c a r hb' hr
          exact ⟨Nat.lt_of_lt_of_le a1 (grow m'), a2⟩
        · refine ⟨by simp [bump], ht, fun q => ⟨fun h => i.voted hb' h, fun h => Or.inl h⟩,
            fun q b h => (i.voteCur _ _ q b hb' h).2.1, fun j hj => ?_⟩
          have : j ≤ s.closed := by omega
          exact ⟨this, i.madeNow j this⟩
      one := fun e m' y z hb' v w => i.one e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      next := fun e m' y z hb' v w => i.next e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | skip m hb hc =>
    have grow : ∀ m', s.cur m' ≤ bump s m m' := by
      intro m'; by_cases h : m' = m
      · subst h; simp [bump]
      · simp [bump, h]
    exact { i with
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := fun m' hb' => by
        by_cases h : m' = m
        · subst h; simp [bump]; omega
        · simp [bump, h]; exact i.curTop m' hb'
      heldSound := i.heldSound
      voteCur := fun e m' q a hb' v => by
        obtain ⟨a1, a2⟩ := i.voteCur e m' q a hb' v
        exact ⟨Nat.le_trans a1 (grow m'), a2⟩
      repCur := fun e m' c a r hb' hr => by
        obtain ⟨a1, a2⟩ := i.repCur e m' c a r hb' hr
        exact ⟨Nat.lt_of_lt_of_le a1 (grow m'), a2⟩
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | badVote m e p t hb =>
    have back : ∀ e' m' q, ¬ N.bad m' → Voted { s with vote := fun e' m' p' t' => s.vote e' m' p' t' ∨ (e' = e ∧ m' = m ∧ p' = p ∧ t' = t) } e' m' q → Voted s e' m' q := by
      intro e' m' q h v
      rcases v with ⟨a, v | ⟨_, a2, _, _⟩⟩ | ⟨c, a, r, v, w⟩
      · exact Or.inl ⟨a, v⟩
      · subst a2; exact absurd hb h
      · exact Or.inr ⟨c, a, r, v, w⟩
    have old : ∀ e' m' q b, ¬ N.bad m' → (s.vote e' m' q b ∨ (e' = e ∧ m' = m ∧ q = p ∧ b = t)) → s.vote e' m' q b := by
      rintro e' m' q b h (v | ⟨_, b2, _, _⟩)
      · exact v
      · subst b2; exact absurd hb h
    exact {
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := i.curTop
      heldSound := i.heldSound
      madeNow := i.madeNow
      madeGrows := i.madeGrows
      repNow := i.repNow
      voteCur := fun e' m' q a hb' v => i.voteCur e' m' q a hb' (old _ _ _ _ hb' v)
      repCur := fun e' m' c a r hb' hr => by
        obtain ⟨a1, a2, a3, a4, a5⟩ := i.repCur e' m' c a r hb' hr
        refine ⟨a1, a2, fun q => ⟨fun h => ?_, fun ⟨b, h⟩ => (a3 q).2 ⟨b, old _ _ q b hb' h⟩⟩,
          fun q b h => a4 q b (old _ _ q b hb' h), a5⟩
        obtain ⟨b, h⟩ := (a3 q).1 h
        exact ⟨b, Or.inl h⟩
      one := fun e m' y z hb' v w => i.one e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      next := fun e m' y z hb' v w => i.next e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | badReport m e c t hb =>
    have back : ∀ e' m' q, ¬ N.bad m' → Voted { s with report := fun e' m' c' t' r' => s.report e' m' c' t' r' ∨ (e' = e ∧ m' = m ∧ c' = c ∧ t' = t ∧ r' = s.now) } e' m' q → Voted s e' m' q := by
      intro e' m' q h v
      rcases v with ⟨a, v⟩ | ⟨c, a, r, v | ⟨_, a2, _, _, _⟩, w⟩
      · exact Or.inl ⟨a, v⟩
      · exact Or.inr ⟨c, a, r, v, w⟩
      · subst a2; exact absurd hb h
    exact {
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := i.curTop
      heldSound := i.heldSound
      madeNow := i.madeNow
      madeGrows := i.madeGrows
      repNow := fun e m' c a r hr => by
        rcases hr with hr | ⟨_, _, _, _, rfl⟩
        · exact i.repNow e m' c a r hr
        · exact Nat.le_refl _
      voteCur := i.voteCur
      repCur := fun e' m' c a r hb' hr => by
        rcases hr with hr | ⟨_, a2, _, _, _⟩
        · exact i.repCur e' m' c a r hb' hr
        · subst a2; exact absurd hb hb'
      one := fun e m' y z hb' v w => i.one e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      next := fun e m' y z hb' v w => i.next e m' y z hb' (back _ _ _ hb' v) (back _ _ _ hb' w)
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | close r T hm =>
    exact {
      clock0 := (x.clock 0 (Nat.zero_le _)).trans i.clock0
      curTop := fun m hb => Nat.le_succ_of_le (i.curTop m hb)
      heldSound := fun j p hj h => by
        by_cases e : j = s.closed + 1
        · subst e
          have h : r.held p := by simpa using h
          obtain ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, _, hh', hh, _⟩ := hm
          rcases ((hh' p).1 ((hh p).1 h).1).1 with z | ⟨z, _⟩
          · exact i.heldSound _ p (Nat.le_refl _) z
          · exact z.1
        · have hj : j ≤ s.closed := by have : j ≤ s.closed + 1 := hj; omega
          rw [x.rcd j hj] at h; exact i.heldSound j p hj h
      chain := by
        refine ⟨by rw [x.rcd 0 (Nat.zero_le _)]; exact i.chain.1, fun k hk => ?_⟩
        rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hk) with h | h
        · rw [x.rcd _ h, x.clock _ h, x.made _ h]
          exact (i.chain.2 k h).ext x (Nat.le_of_lt h) (i.madeNow _ h)
        · subst h
          have := hm.ext x (Nat.le_refl _) (Nat.le_refl _)
          simpa using this
      madeNow := fun j hj => by
        by_cases h : j = s.closed + 1
        · simp [h]
        · have : j ≤ s.closed := by have : j ≤ s.closed + 1 := hj; omega
          rw [x.made j this]; exact i.madeNow j this
      madeGrows := fun j hj => by
        have : j ≤ s.closed := Nat.le_of_lt_succ hj
        rw [x.made j this]
        rcases Nat.lt_or_eq_of_le this with h | h
        · rw [x.made _ h]; exact i.madeGrows j h
        · subst h; simp; exact i.madeNow _ (Nat.le_refl _)
      repNow := i.repNow
      voteCur := i.voteCur
      repCur := fun e m c a r hb hr => by
        obtain ⟨a1, a2, a3, a4, a5⟩ := i.repCur e m c a r hb hr
        refine ⟨a1, a2, a3, a4, fun j hj => ?_⟩
        obtain ⟨b1, b2⟩ := a5 j hj
        exact ⟨Nat.le_succ_of_le b1, by rw [x.made j b1]; exact b2⟩
      one := i.one
      next := fun e m y z hb v w hr => by
        obtain ⟨b1, b2⟩ := i.next e m y z hb v w hr
        exact ⟨Nat.le_succ_of_le b1, by rw [x.rcd e b1]; exact b2⟩
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := accx }
  | accept p e u hu hc =>
    exact { i with
      chain := i.chain.ext x i.madeNow rfl
      clock0 := i.clock0
      curTop := i.curTop
      heldSound := i.heldSound
      keep := fun p e a h => (i.keep p e a h).ext x
      acc := fun p' e' a h => by
        rcases h with h | ⟨rfl, rfl, rfl⟩
        · exact accx p' e' a h
        · exact ⟨hc.ext x (fun m v => by obtain ⟨b, v, _⟩ := v; exact Or.inl ⟨b, v⟩), _, u, hu, hc.2.2.1, fun m v => v⟩ }
  | keep p e hf =>
    exact { i with
      chain := i.chain.ext x i.madeNow rfl
      acc := accx
      keep := fun p' e' a h => by
        rcases h with h | ⟨rfl, rfl, _⟩
        · exact (i.keep p' e' a h).ext x
        · exact hf.ext x }

theorem inv {s : State N} (h : Reach s) : Inv s := by
  have : ∀ a b : State N, Steps a b → Inv a → Inv b := by
    intro a b h
    induction h with
    | refl => exact id
    | step _ h ih => exact fun i => inv_step (ih i) h
  exact this _ _ h inv_start

/-- Nobody can be framed: whoever keeps the rules is never provably guilty, whatever the crooked do. -/
theorem honest_not_guilty {s : State N} (h : Reach s) {m : N.Member} (hb : ¬ N.bad m) : ¬ Guilty s m := by
  have i := inv h
  rintro (⟨e, x, y, v, w, r⟩ | ⟨e, x, y, v, w, r, n⟩ | ⟨e, c, t, r, x, v, w, n⟩)
  · exact i.one e m x y hb v w r
  · exact n (i.next e m x y hb v w r)
  · exact n (((i.repCur e m c t r hb v).2.2.1 x).2 (i.voted hb w))

theorem shown_guilty {s : State N} {m} (h : Shown s m) : Guilty s m := by
  rcases h with h | ⟨e, x, y, a, b, c, _, d⟩ | h
  · exact Or.inl h
  · exact Or.inr (Or.inl ⟨e, x, y, a, b, c, fun z => d z.2⟩)
  · exact Or.inr (Or.inr h)

theorem covers_guilty {s : State N} (h : ∀ e, 3 * wt (N.L e) (Guilty s) ≤ total (N.L e)) : Covers s True (Guilty s) where
  g1 := fun e _ x y a b c => Or.inl ⟨e, x, y, a, b, c⟩
  g2 := fun e _ x y _ a b c d => Or.inr (Or.inl ⟨e, x, y, a, b, c, d⟩)
  g3 := fun e _ c t r x a b d => Or.inr (Or.inr ⟨e, c, t, r, x, a, b, d⟩)
  few := h

theorem covers_shown {s : State N} (h : ∀ e, 3 * wt (N.L e) (Shown s) ≤ total (N.L e)) : Covers s False (Shown s) where
  g1 := fun e _ x y a b c => Or.inl ⟨e, x, y, a, b, c⟩
  g2 := fun e _ x y u a b c d => Or.inr (Or.inl ⟨e, x, y, a, b, c, u.elim id False.elim, fun p => d ⟨u.elim id False.elim, p⟩⟩)
  g3 := fun e _ c t r x a b d => Or.inr (Or.inr ⟨e, c, t, r, x, a, b, d⟩)
  few := h

theorem few_guilty {s : State N} (a : A1 N) (h : Reach s) : Covers s True (Guilty s) := by
  refine covers_guilty fun e => ?_
  have := wt_mono (l := N.L e) (P := Guilty s) (Q := N.bad)
    (fun m g => Classical.byContradiction fun b => honest_not_guilty h b g)
  have := a e
  omega

end Vote
