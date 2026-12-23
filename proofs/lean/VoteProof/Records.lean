import VoteProof.Progress
import VoteProof.Exec
/-! 1. P4: the payee shows his count only when a record shows a quarrel. How much time is left then?
2. Can anybody stop the next record? -/

namespace Vote
open Classical
variable {N : Net} {s : State N}

/-! ### The payee who waits -/

/-- **How long the payee may stay silent.** Suppose record `k + 1` frees a note of a payment `x` that was accepted at time `t` with a count
of epoch `e`. Then, long before, a record `j` of epoch `e` or later had shown the quarrel. From the moment when that record was made at least the
week less two clock errors went by, and from the acceptance the week less the payee's day and four clock errors. -/
theorem time_to_show (a : A1 N) (r : Reach s) (hl : 2 ≤ N.lag) {x : N.Pay} {e t : Nat} (hx : s.accepted x e t) {k : Nat} (hk : k < s.closed)
    {n : N.Note} (ux : N.uses x n) (hfree : (s.rcd (k + 1)).ver n ≠ (s.rcd k).ver n) (hm : N.ver x n < (s.rcd (k + 1)).ver n) :
    ∃ j, e ≤ j ∧ j ≤ k ∧ Quarrelled s j x ∧ s.made j + N.W ≤ s.made (k + 1) + 2 * N.c ∧ t + N.W ≤ s.made (k + 1) + N.D + 4 * N.c := by
  have i := inv r
  have hc := i.chain
  have hf : FinalIn s e x := (i.acc x e t hx).1
  have he : 1 ≤ e := by obtain ⟨_, _, _, ⟨k, h, _⟩ | ⟨k, h, _⟩⟩ := hf <;> omega
  obtain ⟨_, _, _, _, _, Q, held', _, _, _, _, _, _, _, _, _, ver, _, hfr⟩ := hc.2 k hk
  have q : Q n := Classical.byContradiction fun q => hfree ((ver n).2 q)
  rcases hfr with hfr | ⟨h, hfr⟩
  · exact absurd q (hfr n)
  · have hhk := hfr.1
    have hle : e ≤ h + 1 := by
      apply Classical.byContradiction
      intro hgt
      have key : ∀ j', h ≤ j' → j' ≤ s.closed → j' < e → Permits (s.rcd j') x ∧ N.fit j' x → False := by
        intro j' h1 h2 h3 hp
        by_cases h4 : j' ≤ k
        · exact quarrel_not_permitted hfr q ux h1 h4 h3 hf.2.1 hp
        · have := hp.1.1 n ux; have := ver_grows hc n (i := k + 1) j' (by omega) h2; omega
      rcases hf.2.2.2 with ⟨j', e1, e2, e3, e4⟩ | ⟨j', e1, e2, e3, e4, _⟩
      · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
      · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
    have lw : s.made (h + 1) + N.W ≤ s.made (k + 1) + 2 * N.c := by
      by_cases w : 2 * N.c < N.W
      · have := long_week a i hl (d := N.W - 2 * N.c - 1) (by omega) h k Q held' hk hfr; omega
      · have := made_grows i (j := h + 1) (k + 1) (by omega) hk; omega
    have t1 := accepted_soon a i hx he (by omega)
    have t2 := made_grows i (j := e) (h + 1) hle (by omega)
    have t3 := made_grows i (j := max e h) (h + 1) (by omega) (by omega)
    exact ⟨max e h, by omega, by omega, ⟨n, ux, stays_tied hfr (by omega) (by omega) q⟩, by omega, by omega⟩

/-- **Silence costs nothing until a record shows a quarrel:** up to then every record from his epoch on names the payment as spent or held. -/
theorem silence_costs_nothing (a : A1 N) (r : Reach s) {x : N.Pay} {e t : Nat} (hx : s.accepted x e t) {j : Nat} (h1 : e ≤ j) (h2 : j ≤ s.closed)
    (hq : ∀ i, e ≤ i → i ≤ j → ¬ Quarrelled s i x) (hn : ∃ n, N.uses x n) : (s.rcd j).spent x ∨ (s.rcd j).held x := by
  have i := inv r
  have hf : FinalIn s e x := (i.acc x e t hx).1
  have low : ∀ k, k ≤ j → ∀ n, N.uses x n → (s.rcd k).ver n ≤ N.ver x n := by
    intro k
    induction k with
    | zero => intro _ n _; rw [i.chain.1]; exact Nat.zero_le _
    | succ k ih =>
      intro hk n un
      have ih := ih (by omega) n un
      obtain ⟨_, _, _, _, _, Q, held', _, _, _, _, _, _, _, _, _, ver, _, hfr⟩ := i.chain.2 k (by omega)
      by_cases q : Q n
      · rcases hfr with hfr | ⟨h, hfr⟩
        · exact absurd q (hfr n)
        · have hhk := hfr.1
          by_cases hle : e ≤ k
          · exact absurd ⟨n, un, stays_tied hfr (by omega) (Nat.le_refl _) q⟩ (hq k hle (by omega))
          · -- the count is of a later epoch than k: it looks at a record after k, which is after the freeing, or it does not exist
            have key : ∀ j', h ≤ j' → j' ≤ s.closed → j' < e → Permits (s.rcd j') x ∧ N.fit j' x → (s.rcd (k + 1)).ver n ≤ N.ver x n := by
              intro j' g1 g2 g3 hp
              by_cases h4 : j' ≤ k
              · exact absurd hp (quarrel_not_permitted hfr q un g1 h4 g3 hf.2.1)
              · rw [hp.1.1 n un]; exact ver_grows i.chain n j' (by omega) g2
            rcases hf.2.2.2 with ⟨j', e1, e2, e3, e4⟩ | ⟨j', e1, e2, e3, e4, _⟩
            · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
            · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
      · rw [(ver n).2 q]; exact ih
  obtain ⟨n, un⟩ := hn
  rcases named i.chain (few_guilty a r) j h2 x e h1 hf with z | z | z
  · exact Or.inl z
  · exact Or.inr z
  · have := z n un; have := low j (Nat.le_refl _) n un; omega

/-! ### The next record -/

/-- S1: an honest member goes past an epoch without a record only after his report. -/
theorem s1_order (r : Reach s) : ∀ m, ¬ N.bad m → s.cur m ≤ s.closed + 1 ∨ ∃ c a b, s.report (s.closed + 1) m c a b := by
  have key : ∀ u v : State N, Steps u v → u = start N → ∀ m, ¬ N.bad m → v.cur m ≤ v.closed + 1 ∨ ∃ c a b, v.report (v.closed + 1) m c a b := by
    intro u v h
    induction h with
    | refl => rintro rfl m _; exact Or.inl (by simp [start])
    | @step b c hb st ih =>
      intro hu m nb
      have i : Inv b := inv (by subst hu; exact hb)
      have old := ih hu m nb
      cases st with
      | report m₀ t _ hc _ =>
        by_cases e : m = m₀
        · subst e
          by_cases g : b.cur m = b.closed + 1
          · exact Or.inr ⟨_, _, _, Or.inr ⟨g.symm, rfl, rfl, rfl, rfl⟩⟩
          · left; show bump b m m ≤ b.closed + 1; simp only [bump, if_true]; omega
        · rcases old with g | ⟨c, a, d, g⟩
          · left; show bump b m₀ m ≤ b.closed + 1; simp only [bump, e, if_false]; exact g
          · exact Or.inr ⟨c, a, d, Or.inl g⟩
      | skip m₀ _ hc =>
        by_cases e : m = m₀
        · subst e; left; show bump b m m ≤ b.closed + 1; simp only [bump, if_true]; omega
        · rcases old with g | g
          · left; show bump b m₀ m ≤ b.closed + 1; simp only [bump, e, if_false]; exact g
          · exact Or.inr g
      | badReport m₀ e c t => exact old.imp id fun ⟨c, a, d, g⟩ => ⟨c, a, d, Or.inl g⟩
      | close r T _ => exact Or.inl (i.curTop m nb)
      | tick => exact old
      | vote => exact old
      | badVote => exact old
      | accept => exact old
      | keep => exact old
  exact key _ _ r rfl

/-- A weighted middle always exists. -/
theorem middle_exists {M : Type} (l : List (M × Nat)) (P : M → Prop) (tm : M → Nat) :
    ∃ T, wt l P ≤ 2 * wt l (fun m => P m ∧ tm m ≤ T) ∧ wt l P ≤ 2 * wt l (fun m => P m ∧ T ≤ tm m) := by
  have big : ∃ T, ∀ m, m ∈ l.map Prod.fst → tm m ≤ T := by
    induction l with
    | nil => exact ⟨0, by simp⟩
    | cons a l ih =>
      obtain ⟨T, h⟩ := ih
      refine ⟨max T (tm a.1), fun m hm => ?_⟩
      simp only [List.map_cons, List.mem_cons] at hm
      rcases hm with hm | hm
      · subst hm; omega
      · have := h m hm; omega
  have split : ∀ T, wt l P ≤ wt l (fun m => P m ∧ tm m ≤ T) + wt l (fun m => P m ∧ T + 1 ≤ tm m) := by
    intro T
    clear big
    induction l with
    | nil => simp [wt]
    | cons a l ih =>
      obtain ⟨m, w⟩ := a
      simp only [wt]
      by_cases p : P m
      · by_cases q : tm m ≤ T
        · have : ¬ T + 1 ≤ tm m := by omega
          simp only [p, q, this, and_true, and_false, if_true, if_false]; omega
        · have : T + 1 ≤ tm m := by omega
          simp only [p, q, this, and_true, and_false, if_true, if_false]; omega
      · simp only [p, false_and, if_false]; omega
  have key : ∀ T, wt l P ≤ 2 * wt l (fun m => P m ∧ tm m ≤ T) →
      ∃ T, wt l P ≤ 2 * wt l (fun m => P m ∧ tm m ≤ T) ∧ wt l P ≤ 2 * wt l (fun m => P m ∧ T ≤ tm m) := by
    intro T
    induction T with
    | zero => intro h; exact ⟨0, h, by have := wt_mono (l := l) (P := P) (Q := fun m => P m ∧ 0 ≤ tm m) (fun m h => ⟨h, Nat.zero_le _⟩); omega⟩
    | succ T ih =>
      intro h
      by_cases g : wt l P ≤ 2 * wt l (fun m => P m ∧ tm m ≤ T)
      · exact ih g
      · exact ⟨T + 1, h, by have := split T; omega⟩
  obtain ⟨T, h⟩ := big
  exact key T (by have := wt_mono_on (l := l) (P := P) (Q := fun m => P m ∧ tm m ≤ T) (fun m hm p => ⟨p, h m hm⟩); omega)

/-- From any quorum of reports there is a correct record, whatever stands in them and whatever keepers must show. -/
theorem record_exists (i : Inv s) {inc : N.Member → Prop} (q : Quorum (N.L (s.closed + 1)) inc)
    (h : ∀ m, inc m → ∃ c a b, s.report (s.closed + 1) m c a b) : ∃ r T, Made s s.closed r T s.now := by
  have pick : ∀ m, ∃ p : (N.Pay → Prop) × Nat × Nat, inc m → s.report (s.closed + 1) m p.1 p.2.1 p.2.2 := by
    intro m
    by_cases g : inc m
    · obtain ⟨c, a, b, g'⟩ := h m g; exact ⟨(c, a, b), fun _ => g'⟩
    · exact ⟨(fun _ => False, 0, 0), fun g' => absurd g' g⟩
  obtain ⟨rep, hr⟩ := Classical.axiomOfChoice pick
  obtain ⟨T, t1, t2⟩ := middle_exists (N.L (s.closed + 1)) inc fun m => (rep m).2.1
  let shown : N.Pay → Prop := fun p => ∃ e a, s.kept p e a ∧ e ≤ s.closed
  let spent : N.Pay → Prop := fun p => (s.rcd s.closed).spent p ∨ (shown p ∧ Matches (s.rcd s.closed) p)
  let held : N.Pay → Prop := fun p => ((s.rcd s.closed).held p ∨ (Chance s s.closed p ∧ ∃ m, inc m ∧ (rep m).1 p)) ∧ Matches (s.rcd s.closed) p ∧
    ¬ spent p ∧ ∀ q, spent q → ¬ Rival q p
  refine ⟨⟨(s.rcd s.closed).ver, held, spent⟩, T, inc, fun m => (rep m).1, fun m => (rep m).2.1, fun m => (rep m).2.2, shown, fun _ => False, held,
    fun m g => ⟨hr m g, i.repNow _ _ _ _ _ (hr m g)⟩, q, t1, Or.inl t2, ?_, ?_, fun _ => Iff.rfl, fun _ => Iff.rfl, ?_, ?_, ?_, Or.inl fun _ h => h⟩
  · rintro p ⟨e, a, g, l⟩; exact ⟨e, by omega, i.keep p e a g⟩
  · rintro p e a g _ ⟨j, j1, j2, _⟩; exact ⟨e, a, g, by omega⟩
  · intro p; exact ⟨fun h => ⟨h, fun ⟨_, h, _⟩ => h⟩, fun h => h.1⟩
  · intro n; exact ⟨fun h => h.elim, fun _ => rfl⟩
  · rintro p ⟨_, h, _⟩; exact h.elim

/-- **Nobody can stop the next record.** From every reachable state the awake honest members alone, if they are a quorum of the list, report
(those who have not yet), at the same moment, and a correct record can be made of their reports only. What the crooked signed, showed or
hid does not matter. -/
theorem record_never_blocked (r : Reach s) {up : N.Member → Prop} (hup : ∀ m, up m → ¬ N.bad m) (q : Quorum (N.L (s.closed + 1)) up) :
    ∃ t u, Steps s t ∧ Step t u ∧ u.closed = s.closed + 1 ∧ u.now = s.now ∧ t.vote = s.vote ∧
      ∀ e m c a b, t.report e m c a b → s.report e m c a b ∨ up m := by
  have go : ∀ m, up m → ∀ d (s : State N), s.cur m + d = s.closed + 1 → ∃ t, Steps s t ∧ t.closed = s.closed ∧ t.now = s.now ∧ t.vote = s.vote ∧
      t.report = s.report ∧ t.cur m = s.closed + 1 := by
    intro m um d
    induction d with
    | zero => intro s h; exact ⟨s, .refl s, rfl, rfl, rfl, rfl, h⟩
    | succ d ih =>
      intro s h
      obtain ⟨t, a1, a2, a3, a4, a5, a6⟩ := ih { s with cur := bump s m } (by show bump s m m + d = _; simp only [bump, if_true]; omega)
      exact ⟨t, Steps.trans (.step (.refl s) (.skip s m (hup m um) (by omega))) a1, a2, a3, a4, a5, a6⟩
  have key : ∀ (ms : List N.Member) (s : State N), Reach s → ∃ t, Steps s t ∧ t.closed = s.closed ∧ t.now = s.now ∧ t.vote = s.vote ∧
      (∀ e m c a b, t.report e m c a b → s.report e m c a b ∨ up m) ∧ ∀ m, m ∈ ms → up m → ∃ c a b, t.report (s.closed + 1) m c a b := by
    intro ms
    induction ms with
    | nil => intro s _; exact ⟨s, .refl s, rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, fun m h => by simp at h⟩
    | cons m ms ih =>
      intro s r
      have one : ∃ t, Steps s t ∧ t.closed = s.closed ∧ t.now = s.now ∧ t.vote = s.vote ∧
          (∀ e m c a b, t.report e m c a b → s.report e m c a b ∨ up m) ∧ (up m → ∃ c a b, t.report (s.closed + 1) m c a b) := by
        by_cases um : up m
        · rcases s1_order r m (hup m um) with h | h
          · obtain ⟨t, a1, a2, a3, a4, a5, a6⟩ := go m um (s.closed + 1 - s.cur m) s (by omega)
            refine ⟨_, .step a1 (.report t m t.now (hup m um) (by omega) ⟨Nat.le_add_right _ _, Nat.le_add_right _ _⟩), a2, a3, a4, ?_, fun _ => ?_⟩
            · intro e m' c a b h
              rcases h with h | h
              · rw [a5] at h; exact Or.inl h
              · exact Or.inr (h.2.1 ▸ um)
            · exact ⟨_, _, _, Or.inr ⟨a6.symm, rfl, rfl, rfl, rfl⟩⟩
          · exact ⟨s, .refl s, rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, fun _ => h⟩
        · exact ⟨s, .refl s, rfl, rfl, rfl, fun _ _ _ _ _ h => Or.inl h, fun h => absurd h um⟩
      obtain ⟨t, a1, a2, a3, a4, a5, a6⟩ := one
      obtain ⟨u, b1, b2, b3, b4, b5, b6⟩ := ih t (Steps.trans r a1)
      refine ⟨u, a1.trans b1, b2.trans a2, b3.trans a3, b4.trans a4, fun e m c a b h => (b5 e m c a b h).elim (a5 e m c a b) Or.inr, fun m' h h' => ?_⟩
      rcases List.mem_cons.1 h with h | h
      · subst h; obtain ⟨c, a, b, g⟩ := a6 h'; exact ⟨c, a, b, (steps_ext b1).report _ _ _ _ _ g⟩
      · rw [← a2]; exact b6 m' h h'
  obtain ⟨t, a1, a2, a3, a4, a5, a6⟩ := key ((N.L (s.closed + 1)).map Prod.fst) s r
  have i := inv (Steps.trans r a1)
  have q' := q.mono_on (Q := fun m => up m ∧ m ∈ (N.L (s.closed + 1)).map Prod.fst) fun m h g => ⟨g, h⟩
  obtain ⟨rc, T, h⟩ := record_exists i (inc := fun m => up m ∧ m ∈ (N.L (s.closed + 1)).map Prod.fst) (by rw [a2]; exact q')
    (fun m g => by rw [a2]; exact a6 m g.2 g.1)
  exact ⟨t, _, a1, .close t rc T h, by show t.closed + 1 = _; rw [a2], a3, a4, a5⟩

/-- **When it does stop, for ever.** Suppose honest members went on past the running epoch WITHOUT a report, and the others together with all crooks
are no quorum. Then there is never a next record, whatever anybody does, however long one waits.
(No honest member does that in this model. A member of `bhram-vote` b38467a that starts late does: see README.) -/
theorem stuck_for_ever {R : N.Member → Prop} (hR : ∀ m, ¬ R m → ¬ N.bad m ∧ s.closed + 1 < s.cur m ∧ ∀ c a b, ¬ s.report (s.closed + 1) m c a b)
    (hq : ¬ Quorum (N.L (s.closed + 1)) R) {t : State N} (h : Steps s t) : t.closed = s.closed := by
  have key : t.closed = s.closed ∧ ∀ m, ¬ R m → ¬ N.bad m ∧ s.closed + 1 < t.cur m ∧ ∀ c a b, ¬ t.report (s.closed + 1) m c a b := by
    induction h with
    | refl => exact ⟨rfl, hR⟩
    | @step b c _ st ih =>
      obtain ⟨ec, ih⟩ := ih
      cases st with
      | tick => exact ⟨ec, ih⟩
      | vote => exact ⟨ec, ih⟩
      | badVote => exact ⟨ec, ih⟩
      | accept => exact ⟨ec, ih⟩
      | keep => exact ⟨ec, ih⟩
      | report m₀ t _ hc _ =>
        refine ⟨ec, fun m g => ?_⟩
        obtain ⟨a1, a2, a3⟩ := ih m g
        have ne : m ≠ m₀ := by intro e; subst e; omega
        refine ⟨a1, by show _ < bump b m₀ m; simp only [bump, ne, if_false]; exact a2, fun c a d h => ?_⟩
        rcases h with h | h
        · exact a3 c a d h
        · exact ne h.2.1
      | skip m₀ _ hc =>
        refine ⟨ec, fun m g => ?_⟩
        obtain ⟨a1, a2, a3⟩ := ih m g
        have ne : m ≠ m₀ := by intro e; subst e; omega
        exact ⟨a1, by show _ < bump b m₀ m; simp only [bump, ne, if_false]; exact a2, a3⟩
      | badReport m₀ e c t hb =>
        refine ⟨ec, fun m g => ?_⟩
        obtain ⟨a1, a2, a3⟩ := ih m g
        refine ⟨a1, a2, fun c a d h => ?_⟩
        rcases h with h | h
        · exact a3 c a d h
        · exact a1 (h.2.1 ▸ hb)
      | close r T hm =>
        exfalso
        obtain ⟨inc, cont, tm, rl, _, _, _, hin, qi, _⟩ := hm
        rw [ec] at hin qi
        exact hq (qi.mono fun m g => Classical.byContradiction fun z => (ih m z).2.2 _ _ _ (hin m g).1)
  exact key.1

/-- The smallest case: four members with one bond each. Members `b` and `c` started late and opened the epoch after the running one at once.
The two others are no quorum, and no report of `b` or `c` for the running epoch will ever come. -/
theorem late_starters_stop_everything {a b c d : N.Member} (hl : N.L (s.closed + 1) = [(a, 1), (b, 1), (c, 1), (d, 1)])
    (hb : ¬ N.bad b) (hc : ¬ N.bad c) (jb : s.closed + 1 < s.cur b) (jc : s.closed + 1 < s.cur c)
    (rb : ∀ x y z, ¬ s.report (s.closed + 1) b x y z) (rc : ∀ x y z, ¬ s.report (s.closed + 1) c x y z) {t : State N} (h : Steps s t) :
    t.closed = s.closed := by
  refine stuck_for_ever (R := fun m => m ≠ b ∧ m ≠ c) (fun m g => ?_) ?_ h
  · by_cases e : m = b
    · subst e; exact ⟨hb, jb, rb⟩
    · have e' : m = c := Classical.byContradiction fun e' => g ⟨e, e'⟩
      subst e'; exact ⟨hc, jc, rc⟩
  · rw [hl]; unfold Quorum total; simp only [wt]
    rw [if_neg (fun h : b ≠ b ∧ b ≠ c => h.1 rfl), if_neg (fun h : c ≠ b ∧ c ≠ c => h.2 rfl)]
    simp only [if_true]
    split <;> split <;> omega

/-! ### Why the payee's wallet has to come back within four days -/

namespace Exec
/-- One note, signed twice by its owner. Members 0 to 2 honest, 3 crooked. Week 168. -/
def shop : Cfg := ⟨[(0, 1), (1, 1), (2, 1), (3, 1)], [3], [(9, [(0, 0)]), (9, [(0, 0)])], 1, 168, 1⟩
def shopRun : List Ev := [.echo 0 0, .echo 1 0, .forge 3 1 0, .echo 2 1, .report 0, .report 1, .report 2, .lie 3 1 0 [1], .close [0, 2, 3] [],
  .report 0, .report 1, .report 2, .close [0, 1, 2] [], .report 0, .report 1, .report 2, .close [0, 1, 2] [],
  .tick 168, .report 0, .report 1, .report 2, .close [0, 1, 2] []]

/-- The shortest story: payment 0 has a valid count in epoch 1 (three of four voted for it) and is accepted; the payee goes offline.
Record 1 shows the quarrel. He had given the count to nobody, so nobody shows it for the week, and record 4 frees the note, with one crook of four and exact clocks. -/
theorem offline_payee_loses : ∃ y, play shop begin_ shopRun = some y ∧ judge shop y 1 0 = 1 ∧ y.closed = 4 ∧
    (y.recs 1).held = [0, 1] ∧ (y.recs 4).vers = [1] ∧ (y.recs 4).spent = [] := by
  have h : (play shop begin_ shopRun).any (fun y => judge shop y 1 0 == 1 && y.closed == 4 && (y.recs 1).held == [0, 1] &&
      (y.recs 4).vers == [1] && (y.recs 4).spent == []) = true := by decide
  cases e : play shop begin_ shopRun with
  | none => rw [e] at h; cases h
  | some y =>
  rw [e] at h
  simp only [Option.any] at h
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  exact ⟨y, rfl, h.1.1.1.1, h.1.1.1.2, h.1.1.2, h.1.2, h.2⟩

end Exec
end Vote
