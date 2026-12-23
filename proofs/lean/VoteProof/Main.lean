import VoteProof.Week
/-! The results. `Reach s` means: `s` can come about by any order of steps, with crooked members doing anything.
Which assumption a theorem needs is seen in its statement: `A1` (crooked bonds below a third in every list),
and for the freed note the inequality between the clocks. -/

namespace Vote
variable {N : Net} {s t : State N}

/-- **If two conflicting payments are ever both final, then in some member list MORE than a third of all bonds
belongs to members who are provably guilty (G1, G2 or G3).** Nothing is assumed about how many are crooked. -/
theorem two_final_proves_guilt (r : Reach s) {x y : N.Pay} (hx : Final s x) (hy : Final s y) (h : Rival x y) :
    ∃ e, total (N.L e) < 3 * wt (N.L e) (Guilty s) := by
  apply Classical.byContradiction
  intro g
  obtain ⟨k, hx⟩ := hx
  obtain ⟨e, hy⟩ := hy
  exact no_two (inv r).chain (covers_guilty fun e => Nat.le_of_not_lt fun l => g ⟨e, l⟩) hx hy (Or.inr trivial) h

/-- **Rule S6 with the three kinds of evidence is complete.** As soon as the record of the earlier of the two epochs is made,
the evidence against more than a third of a member list lies on the table: signed votes, signed reports, public records. -/
theorem s6_complete (r : Reach s) {x y : N.Pay} {k e : Nat} (hx : FinalIn s k x) (hy : FinalIn s e y) (h : Rival x y)
    (hk : min k e ≤ s.closed) : ∃ e, total (N.L e) < 3 * wt (N.L e) (Shown s) := by
  apply Classical.byContradiction
  intro g
  exact no_two (inv r).chain (covers_shown fun e => Nat.le_of_not_lt fun l => g ⟨e, l⟩) hx hy (Or.inl hk) h

/-- **Rule S6 is just:** it never touches an honest member. -/
theorem s6_just (r : Reach s) {m : N.Member} (hb : ¬ N.bad m) : ¬ Shown s m := fun h => honest_not_guilty r hb (shown_guilty h)

/-- **And no honest member is ever among the guilty.** -/
theorem no_framing (r : Reach s) {m : N.Member} (hb : ¬ N.bad m) : ¬ Guilty s m := honest_not_guilty r hb

/-- **No double payment.** With crooked bonds below a third, two conflicting payments are never both final. -/
theorem no_double_payment (a : A1 N) (r : Reach s) {x y : N.Pay} (hx : Final s x) (hy : Final s y) : ¬ Rival x y :=
  let ⟨_, hx⟩ := hx; let ⟨_, hy⟩ := hy; no_two (inv r).chain (few_guilty a r) hx hy (Or.inr trivial)

theorem Steps.trans {a b c : State N} (h : Steps a b) (g : Steps b c) : Steps a c := by
  induction g with
  | refl => exact h
  | step _ st ih => exact .step ih st

/-- **Final stays final,** through every later record and every change of the member lists: the count goes on to be
valid, no rival ever becomes final, and every record from its epoch on names the payment until its notes are freed. -/
theorem final_stays (a : A1 N) (r : Reach s) {x : N.Pay} {e : Nat} (hx : FinalIn s e x) (h : Steps s t) :
    FinalIn t e x ∧ (∀ y, Rival x y → ¬ Final t y) ∧ ∀ j, e ≤ j → j ≤ t.closed → Names (t.rcd j) x := by
  have r' : Reach t := Steps.trans r h
  have hx' := hx.ext (steps_ext h)
  exact ⟨hx', fun y hr hy => no_double_payment a r' ⟨e, hx'⟩ hy hr,
    fun j h1 h2 => named (inv r').chain (few_guilty a r') j h2 x e h1 hx'⟩

/-- **Written as spent is for ever:** every later record says spent, in the same version. Needs no assumption about bonds or clocks. -/
theorem spent_for_ever (r : Reach s) {x : N.Pay} {i j : Nat} (h : (s.rcd i).spent x) (h1 : i ≤ j) (h2 : j ≤ s.closed) :
    (s.rcd j).spent x ∧ ∀ n, N.uses x n → (s.rcd j).ver n = N.ver x n := by
  have g := spent_stays (inv r).chain h j h1 h2
  exact ⟨g, fun n u => ((good (inv r).chain j h2).spent x g n u).symm⟩

/-- **The week never frees a paid note, and one honest keeper is enough.** Somebody accepted a payment by the rules at time `b`. At most `H` later ONE
honest keeper had a valid count of it on his disk (the payee himself, if he stays online: `H = 0`). Then every later record has the payment as spent or held,
and none of its notes is ever freed; what the payee does after that, and what all other keepers do, does not matter. -/
theorem week_is_safe (a : A1 N) (r : Reach s) (hl : 2 ≤ N.lag) {H : Nat} (hw : N.S + H + N.D + 4 * N.c < N.W)
    {x : N.Pay} {e b e' b' : Nat} (hx : s.accepted x e b) (hk : s.kept x e' b') (hb : b' ≤ b + H) {j : Nat} (hj : j ≤ s.closed) :
    (∀ n, N.uses x n → (s.rcd j).ver n ≤ N.ver x n) ∧
    (e ≤ j → (s.rcd j).spent x ∨ ∀ n, N.uses x n → (s.rcd j).held x n) := by
  have g := accepted_not_freed a r (long_week a (inv r) hl (d := N.S + H + N.D + 2 * N.c) (by omega)) (Nat.le_refl _) hx hk hb j hj
  refine ⟨g, fun he => ?_⟩
  rcases named (inv r).chain (few_guilty a r) j hj x e he ((inv r).acc x e b hx).1 with z | z
  · exact Or.inl z
  · refine Or.inr fun n u => (z n u).resolve_right fun w => ?_
    have := g n u; omega

/-- **The older rule** (the week counted from record `h + 1`) is safe IF records really take more than
`S + D + 2c` of true time from record `h + 1` to the freeing. This is an extra assumption, for example on the pace of records. -/
theorem week_is_safe_by_pace (a : A1 N) (r : Reach s) {H : Nat} (hw : LongWeek s (N.S + H + N.D + 2 * N.c))
    {x : N.Pay} {e b e' b' : Nat} (hx : s.accepted x e b) (hk : s.kept x e' b') (hb : b' ≤ b + H) {j : Nat} (hj : j ≤ s.closed) :
    ∀ n, N.uses x n → (s.rcd j).ver n ≤ N.ver x n :=
  accepted_not_freed a r hw (Nat.le_refl _) hx hk hb j hj

/-- **One note pays one payee, also across freeings:** two accepted payments, each with an honest keeper, never share a note, in whatever versions. -/
theorem one_note_one_payee (a : A1 N) (r : Reach s) (hl : 2 ≤ N.lag) {H : Nat} (hw : N.S + H + N.D + 4 * N.c < N.W)
    {x y : N.Pay} {e b e' b' f g f' g' : Nat} (hx : s.accepted x e b) (kx : s.kept x f g) (hg : g ≤ b + H)
    (hy : s.accepted y e' b') (ky : s.kept y f' g') (hg' : g' ≤ b' + H) {n : N.Note}
    (ux : N.uses x n) (uy : N.uses y n) : x = y := by
  have i := inv r
  have fx := (i.acc x e b hx).1
  have fy := (i.acc y e' b' hy).1
  have at_ : ∀ {z : N.Pay} {k : Nat}, FinalIn s k z → N.uses z n → ∃ j, j ≤ s.closed ∧ N.ver z n = (s.rcd j).ver n := by
    intro z k f u
    rcases f.2.2.2 with ⟨j, _, h, p, _⟩ | ⟨j, _, h, p, _⟩ <;> exact ⟨j, h, p.1 n u⟩
  obtain ⟨j, hj, vx⟩ := at_ fx ux
  obtain ⟨j', hj', vy⟩ := at_ fy uy
  have h1 := (week_is_safe a r hl hw hy ky hg' hj).1 n uy
  have h2 := (week_is_safe a r hl hw hx kx hg hj').1 n ux
  apply Classical.byContradiction
  intro ne
  exact no_double_payment a r ⟨e, fx⟩ ⟨e', fy⟩ ⟨ne, n, ux, uy, by omega⟩

/-- What an honest member signed had real inputs and passed his own check. -/
theorem signed_real (a : A1 N) (r : Reach s) :
    ∀ e m p, ¬ N.bad m → Voted s e m p → ∀ n, N.uses p n → Real s n := by
  have key : ∀ u v : State N, Steps u v → u = start N → ∀ e m p, ¬ N.bad m → Voted v e m p → ∀ n, N.uses p n → Real v n := by
    intro u v h
    induction h with
    | refl => rintro rfl e m p _ v; rcases v with ⟨_, h⟩ | ⟨_, _, _, h, _⟩ <;> exact h.elim
    | @step b c hb st ih =>
      intro hu e m p nb v n un
      have ih := ih hu
      have ib : Inv b := inv (by subst hu; exact hb)
      have x := step_ext st
      -- the payment was signed before this step, or this step is the honest vote
      have old : Voted b e m p → Real c n := fun w => (ih e m p nb w n un).ext x
      have real_final : ∀ q, Final b q → ∀ n', N.uses q n' → Real b n' := by
        rintro q ⟨k, f⟩ n' u'
        obtain ⟨m', w, nb'⟩ := quorum_honest (few_bad a k) f.2.2.1
        exact ih k m' q nb' w n' u'
      obtain ⟨t, v⟩ := (inv_step ib st).voted nb v
      cases st with
      | tick => exact old (Or.inl ⟨t, v⟩)
      | vote m₀ p₀ t₀ _ _ _ _ _ _ m5 =>
        rcases v with v | ⟨_, _, rfl, _⟩
        · exact old (Or.inl ⟨t, v⟩)
        · rcases m5 n un with h | ⟨q, o, h⟩
          · exact .born h
          · have fq : Final b q := by
              rcases h with h | ⟨j, hj, h⟩
              · exact h
              · obtain ⟨k, _, f⟩ := (good ib.chain j hj).real q h; exact ⟨k, f⟩
            exact .paid (fq.ext x) (fun n' u' => (real_final q fq n' u').ext x) o
      | report => exact old (Or.inl ⟨t, v⟩)
      | skip => exact old (Or.inl ⟨t, v⟩)
      | badVote m₀ e₀ p₀ t₀ hb₀ =>
        rcases v with v | ⟨_, rfl, _, _⟩
        · exact old (Or.inl ⟨t, v⟩)
        · exact absurd hb₀ nb
      | badReport => exact old (Or.inl ⟨t, v⟩)
      | close => exact old (Or.inl ⟨t, v⟩)
      | accept => exact old (Or.inl ⟨t, v⟩)
      | keep => exact old (Or.inl ⟨t, v⟩)
  exact key _ _ r rfl

/-- **No payment from a note that does not exist, and none without the owner.** Every input of a final payment was made by a block or by
another final payment whose own inputs are real in the same way, down to coins made by blocks; and the payment passed
the check of an honest member (owner's slip or private proof, sums, network id). -/
theorem no_payment_from_nothing (a : A1 N) (r : Reach s) {x : N.Pay} (hx : Final s x) :
    N.sound x ∧ ∀ n, N.uses x n → Real s n := by
  obtain ⟨e, f⟩ := hx
  obtain ⟨m, v, nb⟩ := quorum_honest (few_bad a e) f.2.2.1
  obtain ⟨b, w⟩ := (inv r).voted nb v
  exact ⟨((inv r).voteCur e m x b nb w).2.2, signed_real a r e m x nb v⟩

end Vote
