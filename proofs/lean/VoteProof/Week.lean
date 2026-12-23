import VoteProof.Honest
/-! Section 6 with clocks: the freeing of a quarrelled note never takes a note from somebody who was paid. -/

namespace Vote
variable {N : Net} {s : State N}

theorem few_bad (a : A1 N) : ∀ e, 3 * wt (N.L e) N.bad ≤ total (N.L e) := fun e => Nat.le_of_lt (a e)

theorem made_grows (i : Inv s) {j : Nat} : ∀ k, j ≤ k → k ≤ s.closed → s.made j ≤ s.made k := by
  intro k h
  induction h with
  | refl => intro _; exact Nat.le_refl _
  | step _ ih => intro hk; exact Nat.le_trans (ih (Nat.le_of_succ_le hk)) (i.madeGrows _ hk)

/-- Lemma 2 of the paper (fresh votes): a count of epoch `e` is accepted at most a day and two clock errors after record `e`. -/
theorem accepted_soon (a : A1 N) (i : Inv s) {p : N.Pay} {e t : Nat} (h : s.accepted p e t)
    (h1 : 1 ≤ e) (h2 : e ≤ s.closed) : t ≤ s.made e + N.D + 2 * N.c := by
  obtain ⟨_, V, u, hu, qV, hV⟩ := i.acc p e t h
  obtain ⟨k, rfl⟩ : ∃ k, e = k + 1 := ⟨e - 1, by omega⟩
  obtain ⟨inc, cont, tm, rl, _, _, _, hin, qi, _⟩ := i.chain.2 k h2
  obtain ⟨m, v, im, nb⟩ := overlap (few_bad a (k + 1)) qV qi
  obtain ⟨b, vb, hb⟩ := hV m v
  obtain ⟨hr, hF⟩ := hin m im
  have := (i.repCur _ _ _ _ _ nb hr).2.2.2.1 p b vb
  obtain ⟨_, _⟩ := hu
  obtain ⟨_, _⟩ := hb
  omega

/-- The time written in a record is at most a clock error ahead of the moment it was made. -/
theorem clock_le (a : A1 N) (i : Inv s) : ∀ k, k ≤ s.closed → s.clock k ≤ s.made k + N.c := by
  intro k
  induction k with
  | zero => intro _; rw [i.clock0]; exact Nat.zero_le _
  | succ k ih =>
    intro hk
    obtain ⟨inc, _, tm, rl, _, _, _, hin, qi, _, high, _⟩ := i.chain.2 k hk
    rcases high with high | high
    · obtain ⟨m, ⟨im, le⟩, nb⟩ := half_honest (few_bad a (k + 1)) qi high
      have n2 := (hin m im).2
      obtain ⟨_, ⟨_, _⟩, _⟩ := i.repCur _ _ _ _ _ nb (hin m im).1
      omega
    · have := ih (by omega); have := i.madeGrows k hk; omega

/-- From the record after the first one that shows a quarrel until its freeing, more than `d` of true time goes by. -/
def LongWeek (s : State N) (d : Nat) : Prop :=
  ∀ h i Q held', i < s.closed → FreeOK s h i (s.clock (i + 1)) Q held' → s.made (h + 1) + d < s.made (i + 1)

/-- With the week counted from the time in record `h + 2` or later, the clocks guarantee it. -/
theorem long_week (a : A1 N) (i : Inv s) (hl : 2 ≤ N.lag) {d : Nat} (hd : d + 2 * N.c < N.W) : LongWeek s d := by
  intro h k Q held' hk hf
  obtain ⟨_, hlk, _, _, _, _, hw, _⟩ := hf
  -- the time in record h + lag is not much earlier than record h + 1 was made: its reporters had record h + lag - 1
  obtain ⟨g, hg⟩ : ∃ g, h + N.lag = g + 1 := ⟨h + N.lag - 1, by omega⟩
  obtain ⟨inc, _, tm, rl, _, _, _, hin, qi, low, _⟩ := i.chain.2 g (by omega)
  obtain ⟨m, ⟨im, le⟩, nb⟩ := half_honest (few_bad a (g + 1)) qi low
  obtain ⟨_, n1, _, _, n2⟩ := i.repCur _ _ _ _ _ nb (hin m im).1
  have n3 := (n2 g rfl).2
  have n4 := made_grows i (j := h + 1) g (by omega) (by omega)
  -- the time in the freeing record is not much later than that record was made
  have n5 := clock_le a i (k + 1) hk
  rw [hg] at hw
  obtain ⟨_, _⟩ := n1
  omega

/-- While a quarrel stands, every record of that time shows it. -/
theorem stays_tied {h k T : Nat} {Q : N.Note → Prop} {held' : N.Pay → Prop} (hf : FreeOK s h k T Q held') {j : Nat}
    (h1 : h ≤ j) (h2 : j ≤ k) {n : N.Note} (hQ : Q n) : Tied (s.rcd j) j n := by
  obtain ⟨_, _, ht, hc, hsame, _, _, hbar⟩ := hf
  have same := (hsame j h1 h2).2
  have := ht n hQ
  induction this with
  | @two n p q hp hq ne up uq => exact .two ((same p ⟨n, hQ, up⟩).2 hp) ((same q ⟨n, hQ, uq⟩).2 hq) ne up uq
  | @over n p hp up hl => exact .over ((same p ⟨n, hQ, up⟩).2 hp) up (Nat.le_trans hl h1)
  | @barred n p hp up hb => exact .barred ((same p ⟨n, hQ, up⟩).2 hp) up (hbar j h1 h2 p ⟨n, hQ, up⟩ hb)
  | @hangs n n' p _ hp un un' ih =>
    have q := hc p n' n hp un' hQ un
    exact .hangs (ih q) ((same p ⟨n, q, un⟩).2 hp) un un'

/-- Theorem 3 of the paper. A payment was accepted at time `t`, and at most `H` later an honest keeper (or the payee himself, `H = 0`) had a
valid count of it, of whatever epoch: no record ever frees one of its notes. -/
theorem accepted_not_freed (a : A1 N) (r : Reach s) {d H : Nat} (hw : LongWeek s d) (hd : N.S + H + N.D + 2 * N.c ≤ d)
    {x : N.Pay} {e t e' b : Nat} (hx : s.accepted x e t) (hk' : s.kept x e' b) (hb : b ≤ t + H) :
    ∀ j, j ≤ s.closed → ∀ n, N.uses x n → (s.rcd j).ver n ≤ N.ver x n := by
  have i := inv r
  have hc := i.chain
  have hf : FinalIn s e x := (i.acc x e t hx).1
  have hf' : FinalIn s e' x := i.keep x e' b hk'
  have pos : ∀ f, FinalIn s f x → 1 ≤ f := by
    intro f h; obtain ⟨_, _, _, ⟨k, h, _⟩ | ⟨k, h, _⟩⟩ := h <;> omega
  intro j
  induction j with
  | zero => intro _ n _; rw [hc.1]; exact Nat.zero_le _
  | succ k ih =>
    intro hk n un
    have ih := ih (by omega) n un
    have hmade := hc.2 k hk
    obtain ⟨inc, cont, tm, rl, shown, Q, held', _, _, _, _, _, hduty, hsp, _, _, hv, hQs, hfree⟩ := hmade
    by_cases q : Q n
    · rcases hfree with h | ⟨h, hfr⟩
      · exact absurd q (h n)
      · have hhk := hfr.1
        -- a count of an epoch after h + 1 does not exist before the freeing
        have late : ∀ f, FinalIn s f x → ¬ f ≤ h + 1 → (s.rcd (k + 1)).ver n ≤ N.ver x n := by
          intro f hf hle
          have key : ∀ j', h ≤ j' → j' ≤ s.closed → j' < f → Permits (s.rcd j') x ∧ N.fit j' x → (s.rcd (k + 1)).ver n ≤ N.ver x n := by
            intro j' h1 h2 h3 hp
            by_cases h4 : j' ≤ k
            · exact absurd hp (quarrel_not_permitted hfr q un h1 h4 h3 hf.2.1)
            · rw [hp.1.1 n un]; exact ver_grows hc n j' (by omega) h2
          rcases hf.2.2.2 with ⟨j', e1, e2, e3, e4⟩ | ⟨j', e1, e2, e3, e4, _⟩
          · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
          · exact key j' (by omega) e2 (by omega) ⟨e3, e4⟩
        by_cases hle : e ≤ h + 1
        · by_cases hle' : e' ≤ h + 1
          · -- both counts are old enough: the keeper had time to show his
            have nsp : ¬ (s.rcd (k + 1)).spent x := hQs x ⟨n, q, un⟩
            rcases named hc (few_guilty a r) k (by omega) x e (by omega) hf with z | z | z
            · exact absurd ((hsp x).2 (Or.inl z)) nsp
            · have t1 := accepted_soon a i hx (pos e hf) (by omega)
              have t2 := made_grows i (j := e) (h + 1) hle (by omega)
              have t3 := hw h k Q held' hk hfr
              have t4 := made_grows i (j := max e' h) (h + 1) (by omega) (by omega)
              have := hduty x e' b hk' (by omega) ⟨max e' h, by omega, by omega,
                ⟨n, un, stays_tied hfr (by omega) (by omega) q⟩, by omega⟩
              exact absurd ((hsp x).2 (Or.inr ⟨this, (good hc k (by omega)).held x z⟩)) nsp
            · have := z n un; omega
          · exact late e' hf' hle'
        · exact late e hf hle
    · rw [(hv n).2 q]; exact ih

end Vote
