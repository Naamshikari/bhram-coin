import VoteProof.Main
/-! Runs of the machine, step by step. They show that the theorems speak about something that can happen,
and that two rules of the paper are weaker than the paper says. -/

namespace Vote
open Classical
noncomputable section

/-- Four members with one bond each, one note `()`, two payments `true` and `false` that both spend it. -/
abbrev four (bad : Fin 4 → Prop) (ver : Bool → Nat) (last : Bool → Nat) (c D S W lag : Nat) : Net where
  Member := Fin 4
  Note := Unit
  Pay := Bool
  L := fun _ => [(0, 1), (1, 1), (2, 1), (3, 1)]
  bad := bad
  uses := fun _ _ => True
  ver := fun p _ => ver p
  last := last
  outs := fun _ _ => False
  born := fun _ => True
  sound := fun _ => True
  fit := fun _ _ => True
  bars := fun _ _ => False
  barsFit := fun _ _ h => h.elim
  c := c
  D := D
  S := S
  W := W
  lag := lag

variable {N : Net}

/-- What stands as held before a freeing (S2, S3), for chosen reports `inc`, `cont` and no counts shown. -/
def heldNext (s : State N) (inc : N.Member → Prop) (cont : N.Member → N.Pay → Prop) (p : N.Pay) : Prop :=
  ((s.rcd s.closed).held p ∨ (Chance s s.closed p ∧ ∃ m, inc m ∧ cont m p)) ∧
    Matches (s.rcd s.closed) p ∧ ¬ (s.rcd s.closed).spent p ∧ ∀ q, (s.rcd s.closed).spent q → ¬ Rival q p

/-- The record that the rules give for these reports when the notes `Q` are freed. -/
def next (s : State N) (inc : N.Member → Prop) (cont : N.Member → N.Pay → Prop) (Q : N.Note → Prop) : Rec N where
  ver := fun n => (s.rcd s.closed).ver n + if Q n then 1 else 0
  spent := (s.rcd s.closed).spent
  held := fun p => heldNext s inc cont p ∧ ¬ Touches Q p

theorem next_made {s : State N} {inc : N.Member → Prop} {cont : N.Member → N.Pay → Prop} {tm rl : N.Member → Nat} {T : Nat} {Q : N.Note → Prop}
    (h1 : ∀ m, inc m → s.report (s.closed + 1) m (cont m) (tm m) (rl m) ∧ rl m ≤ s.now)
    (h2 : Quorum (N.L (s.closed + 1)) inc)
    (h3 : wt (N.L (s.closed + 1)) inc ≤ 2 * wt (N.L (s.closed + 1)) (fun m => inc m ∧ tm m ≤ T))
    (h4 : wt (N.L (s.closed + 1)) inc ≤ 2 * wt (N.L (s.closed + 1)) (fun m => inc m ∧ T ≤ tm m))
    (h5 : ∀ p e a, s.kept p e a → s.now ≤ a + N.S)
    (h6 : ∀ p, ¬ (s.rcd s.closed).spent p)
    (h7 : (∀ n, ¬ Q n) ∨ ∃ h, FreeOK s h s.closed T Q (heldNext s inc cont)) :
    Made s s.closed (next s inc cont Q) T s.now := by
  refine ⟨inc, cont, tm, rl, fun _ => False, Q, _, h1, h2, h3, Or.inl h4, fun _ h => h.elim, ?_, ?_, fun _ => Iff.rfl,
    fun _ => Iff.rfl, ?_, fun p _ => h6 p, h7⟩
  · intro p e a h h' _; have := h5 p e a h; omega
  · intro p; simp [next]
  · intro n; constructor <;> intro h <;> simp [next, h]

/-! ### 1. The punishment of rule S6 alone misses real double payments

Members 1 and 2 are crooked (half of the bonds, so A1 is broken on purpose). They never sign two rivals in one epoch.
They echo `true` in epoch 1, leave it out of their reports, and echo `false` in epoch 2. Both payments are final,
and rule S6 of the paper ("two votes for the same epoch that echo rivals") finds nobody. G3 finds both. -/

abbrev N1 : Net := four (fun m => m = 1 ∨ m = 2) (fun _ => 0) (fun _ => 9) 0 0 0 0 2

namespace Run1
def a1 : State N1 := { start N1 with vote := fun e' m' p' t' => (start N1).vote e' m' p' t' ∨ (e' = (start N1).cur (0 : Fin 4) ∧ m' = (0 : Fin 4) ∧ p' = true ∧ t' = 0) }
def a2 : State N1 := { a1 with vote := fun e' m' p' t' => a1.vote e' m' p' t' ∨ (e' = 1 ∧ m' = (1 : Fin 4) ∧ p' = true ∧ t' = 0) }
def a3 : State N1 := { a2 with vote := fun e' m' p' t' => a2.vote e' m' p' t' ∨ (e' = 1 ∧ m' = (2 : Fin 4) ∧ p' = true ∧ t' = 0) }
def a4 : State N1 := { a3 with
  report := fun e' m' c' t' r' => a3.report e' m' c' t' r' ∨ (e' = a3.cur (3 : Fin 4) ∧ m' = (3 : Fin 4) ∧ c' = (fun p => Voted a3 (a3.cur (3 : Fin 4)) (3 : Fin 4) p) ∧ t' = 0 ∧ r' = a3.now)
  cur := bump a3 (3 : Fin 4) }
def a5 : State N1 := { a4 with report := fun e' m' c' t' r' => a4.report e' m' c' t' r' ∨ (e' = 1 ∧ m' = (1 : Fin 4) ∧ c' = (fun _ => False) ∧ t' = 0 ∧ r' = a4.now) }
def a6 : State N1 := { a5 with report := fun e' m' c' t' r' => a5.report e' m' c' t' r' ∨ (e' = 1 ∧ m' = (2 : Fin 4) ∧ c' = (fun _ => False) ∧ t' = 0 ∧ r' = a5.now) }
def cont (m : Fin 4) : Bool → Prop := if m = 3 then (fun p => Voted a3 (a3.cur (3 : Fin 4)) (3 : Fin 4) p) else fun _ => False
def r1 : Rec N1 := next a6 (fun m : Fin 4 => m ≠ 0) cont (fun _ => False)
def a7 : State N1 := { a6 with
  closed := a6.closed + 1
  rcd := fun j => if j = a6.closed + 1 then r1 else a6.rcd j
  made := fun j => if j = a6.closed + 1 then a6.now else a6.made j
  clock := fun j => if j = a6.closed + 1 then 0 else a6.clock j }
def a8 : State N1 := { a7 with vote := fun e' m' p' t' => a7.vote e' m' p' t' ∨ (e' = a7.cur (3 : Fin 4) ∧ m' = (3 : Fin 4) ∧ p' = false ∧ t' = 0) }
def a9 : State N1 := { a8 with vote := fun e' m' p' t' => a8.vote e' m' p' t' ∨ (e' = 2 ∧ m' = (1 : Fin 4) ∧ p' = false ∧ t' = 0) }
def a10 : State N1 := { a9 with vote := fun e' m' p' t' => a9.vote e' m' p' t' ∨ (e' = 2 ∧ m' = (2 : Fin 4) ∧ p' = false ∧ t' = 0) }

theorem noCont (m : Fin 4) (p : Bool) : ¬ cont m p := by
  unfold cont; split
  · simp [Voted, a3, a2, a1, start, bump]
  · exact id

theorem r1_empty : (∀ n, r1.ver n = 0) ∧ (∀ p, ¬ r1.held p) ∧ ∀ p, ¬ r1.spent p := by
  refine ⟨fun n => ?_, fun p => ?_, fun p => ?_⟩
  · simp [r1, next, a6, a5, a4, a3, a2, a1, start, bump, Rec.empty]
  · rintro ⟨⟨h | ⟨_, m, _, h⟩, _⟩, _⟩
    · simp [a6, a5, a4, a3, a2, a1, start, bump, Rec.empty] at h
    · exact noCont m p h
  · simp [r1, next, a6, a5, a4, a3, a2, a1, start, bump, Rec.empty]

theorem r1_permits (p : Bool) : Permits r1 p :=
  ⟨fun n _ => (r1_empty.1 n).symm, fun q _ _ _ => ⟨fun h => absurd h (r1_empty.2.1 q), r1_empty.2.2 q⟩⟩

theorem made : Made a6 a6.closed r1 0 a6.now := by
  refine next_made (tm := fun _ => 0) (rl := fun _ => 0) ?_ ?_ ?_ ?_ ?_ ?_ (Or.inl fun _ h => h)
  · intro m h
    have h : m = 1 ∨ m = 2 ∨ m = 3 := by revert m; decide
    rcases h with rfl | rfl | rfl <;> simp [a6, a5, a4, a3, a2, a1, start, cont]
  · simp [Quorum, total, wt]
  · simp [wt]
  · simp [wt]
  · intro p e a h; exact h.elim
  · intro p; simp [a6, a5, a4, a3, a2, a1, start, bump, Rec.empty]

theorem reach : Reach a10 := by
  have b1 : Steps (start N1) a1 := .step (.refl _) (.vote (start N1) (0 : Fin 4) true 0 (by simp) trivial (by simp [start]) (by simp [Near, start, bump])
    (by intro q h; simp [Voted, start, bump] at h) (by intro q e _ h; simp [Voted, start, bump] at h) (fun _ _ => Or.inl trivial))
  have b2 : Steps (start N1) a2 := .step b1 (.badVote a1 (1 : Fin 4) 1 true 0 (by simp))
  have b3 : Steps (start N1) a3 := .step b2 (.badVote a2 (2 : Fin 4) 1 true 0 (by simp))
  have b4 : Steps (start N1) a4 := .step b3 (.report a3 (3 : Fin 4) 0 (by simp) (by simp [a3, a2, a1, start, bump]) (by simp [Near, a3, a2, a1, start, bump]))
  have b5 : Steps (start N1) a5 := .step b4 (.badReport a4 (1 : Fin 4) 1 (fun _ => False) 0 (by simp))
  have b6 : Steps (start N1) a6 := .step b5 (.badReport a5 (2 : Fin 4) 1 (fun _ => False) 0 (by simp))
  have b7 : Steps (start N1) a7 := .step b6 (.close a6 r1 0 made)
  have b8 : Steps (start N1) a8 := .step b7 (.vote a7 (3 : Fin 4) false 0 (by simp) trivial (by simp [a7, a6, a5, a4, a3, a2, a1, start, bump])
    (by simp [Near, a7, a6, a5, a4, a3, a2, a1, start, bump])
    (by intro q h; simp [Voted, a7, a6, a5, a4, a3, a2, a1, start, bump] at h)
    (by intro q e _ h; simp [Voted, a7, a6, a5, a4, a3, a2, a1, start, bump] at h; obtain ⟨c, ⟨_, rfl⟩, h⟩ := h; exact h.elim) (fun _ _ => Or.inl trivial))
  have b9 : Steps (start N1) a9 := .step b8 (.badVote a8 (1 : Fin 4) 2 false 0 (by simp))
  exact .step b9 (.badVote a9 (2 : Fin 4) 2 false 0 (by simp))

theorem votes {e m p} (h : Voted a10 e m p) : (e = 1 ∧ p = true) ∨ (e = 2 ∧ p = false) := by
  simp only [Voted, a10, a9, a8, a7, a6, a5, a4, a3, a2, a1, start, bump] at h
  rcases h with ⟨t, h⟩ | ⟨c, t, r, h, h'⟩
  · simp [bump] at h; rcases h with ((((h | h) | h) | h) | h) | h <;> simp [h]
  · simp at h
    rcases h with (h | h) | h
    · obtain ⟨_, _, rfl, _⟩ := h; simp at h'
    · obtain ⟨_, _, rfl, _⟩ := h; exact h'.elim
    · obtain ⟨_, _, rfl, _⟩ := h; exact h'.elim
end Run1

/-- Both rivals are final although NO member at all signed rivals in one epoch: rule S6 as written would punish nobody. -/
theorem s6_alone_is_not_enough : ∃ s : State N1, Reach s ∧ Final s (true : Bool) ∧ Final s (false : Bool) ∧ Rival (N := N1) true false ∧
    ∀ e m x y, Voted s e m x → Voted s e m y → ¬ Rival x y := by
  refine ⟨Run1.a10, Run1.reach, ⟨1, ?_⟩, ⟨2, ?_⟩, ⟨by decide, (), trivial, trivial, rfl⟩, ?_⟩
  · refine ⟨trivial, by decide, ?_, Or.inl ⟨0, rfl, Nat.zero_le _, ?_⟩⟩
    · simp [Quorum, total, wt, Voted, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start, bump]
    · refine ⟨?_, trivial⟩; constructor <;> simp [Matches, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start, bump, Rec.empty]
  · refine ⟨trivial, by decide, ?_, Or.inl ⟨1, rfl, ?_, ?_⟩⟩
    · simp [Quorum, total, wt, Voted, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start, bump]
    · simp [Run1.a10, Run1.a9, Run1.a8, Run1.a7]
    · have : Run1.a10.rcd 1 = Run1.r1 := by simp [Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start, bump]
      rw [this]; exact ⟨Run1.r1_permits false, trivial⟩
  · intro e m x y hx hy h
    rcases Run1.votes hx with ⟨a, b⟩ | ⟨a, b⟩ <;> rcases Run1.votes hy with ⟨c, d⟩ | ⟨c, d⟩
    · exact h.1 (b.trans d.symm)
    · omega
    · omega
    · exact h.1 (b.trans d.symm)

/-! ### 2. The week as the paper counts it can rob an honest payee

`lag = 1` is the paper's rule: the week is counted from the time written in the record after the first one that shows the quarrel.
Members 0, 1, 2 are honest, 3 is crooked (a quarter, so A1 holds). All clocks are exact, the payee's day is 24, the time to
show a count 96, the week 168. The owner signs `true` and `false` for one note. Record 2 waits for a late report until
hour 120, but its middle time says 0. At hour 120 a payee accepts `true` by the rules. At hour 168, 48 hours later, the note is freed. -/

abbrev N2 : Net := four (fun m => m = 3) (fun _ => 0) (fun _ => 9) 0 24 96 168 1

namespace Run2
def b1 : State N2 := { start N2 with
  vote := fun e' m' p' t' => (start N2).vote e' m' p' t' ∨ (e' = (start N2).cur (0 : Fin 4) ∧ m' = (0 : Fin 4) ∧ p' = false ∧ t' = 0) }
def b2 : State N2 := { b1 with
  report := fun e' m' c' t' r' => b1.report e' m' c' t' r' ∨ (e' = b1.cur (0 : Fin 4) ∧ m' = (0 : Fin 4) ∧ c' = (fun p => Voted b1 (b1.cur (0 : Fin 4)) (0 : Fin 4) p) ∧ t' = 0 ∧ r' = b1.now)
  cur := bump b1 (0 : Fin 4) }
def b3 : State N2 := { b2 with
  report := fun e' m' c' t' r' => b2.report e' m' c' t' r' ∨ (e' = b2.cur (1 : Fin 4) ∧ m' = (1 : Fin 4) ∧ c' = (fun p => Voted b2 (b2.cur (1 : Fin 4)) (1 : Fin 4) p) ∧ t' = 0 ∧ r' = b2.now)
  cur := bump b2 (1 : Fin 4) }
def b4 : State N2 := { b3 with
  report := fun e' m' c' t' r' => b3.report e' m' c' t' r' ∨ (e' = b3.cur (2 : Fin 4) ∧ m' = (2 : Fin 4) ∧ c' = (fun p => Voted b3 (b3.cur (2 : Fin 4)) (2 : Fin 4) p) ∧ t' = 0 ∧ r' = b3.now)
  cur := bump b3 (2 : Fin 4) }
def b5 : State N2 := { b4 with
  report := fun e' m' c' t' r' => b4.report e' m' c' t' r' ∨ (e' = 1 ∧ m' = (3 : Fin 4) ∧ c' = (fun p => p = true) ∧ t' = 0 ∧ r' = b4.now) }
theorem r1 : Steps (start N2) b1 := .step (.refl _) (
  .vote (start N2) (0 : Fin 4) false 0 (by simp) trivial (by simp [start, bump, Near]) (by simp [start, bump, Near])
    (by intro q h; revert h; cases q <;> simp [Voted, Rival, start, bump])
    (by intro q e he h; revert he h; cases q <;> simp [Voted, Rival, start, bump] <;> omega) (fun _ _ => Or.inl trivial))
theorem r2 : Steps (start N2) b2 := .step r1 (
  .report b1 (0 : Fin 4) 0 (by simp) (by simp [b1, start, bump, Near]) (by simp [b1, start, bump, Near]))
theorem r3 : Steps (start N2) b3 := .step r2 (
  .report b2 (1 : Fin 4) 0 (by simp) (by simp [b2, b1, start, bump, Near]) (by simp [b2, b1, start, bump, Near]))
theorem r4 : Steps (start N2) b4 := .step r3 (
  .report b3 (2 : Fin 4) 0 (by simp) (by simp [b3, b2, b1, start, bump, Near]) (by simp [b3, b2, b1, start, bump, Near]))
theorem r5 : Steps (start N2) b5 := .step r4 (
  .badReport b4 (3 : Fin 4) 1 (fun p => p = true) 0 (by simp))
def cR1 (m : Fin 4) : Bool → Prop := if m = 0 then (fun p => Voted b1 (b1.cur (0 : Fin 4)) (0 : Fin 4) p) else if m = 1 then (fun p => Voted b2 (b2.cur (1 : Fin 4)) (1 : Fin 4) p) else fun p => p = true
def R1 : Rec N2 := next b5 (fun m : Fin 4 => m ≠ 2) cR1 (fun _ => False)
theorem R1_spent (p : Bool) : ¬ R1.spent p := by simp [R1, next, b5, b4, b3, b2, b1, start, bump, Rec.empty]
theorem R1_ver (n : Unit) : R1.ver n = 0 := by simp [R1, next, b5, b4, b3, b2, b1, start, bump, Rec.empty]
theorem R1_held (p : Bool) : R1.held p := by
  refine ⟨⟨Or.inr ⟨⟨trivial, by simp [b5, b4, b3, b2, b1, start, bump], Or.inl ⟨⟨?_, ?_⟩, trivial⟩⟩, ?_⟩, ?_, ?_, ?_⟩, ?_⟩
  · intro n _; simp [b5, b4, b3, b2, b1, start, bump, Rec.empty]
  · intro q n _ _; simp [b5, b4, b3, b2, b1, start, bump, Rec.empty]
  · cases p
    · exact ⟨(0 : Fin 4), by decide, by simp [cR1, Voted, b1, start]⟩
    · exact ⟨(3 : Fin 4), by decide, by simp [cR1]⟩
  · intro n _; simp [b5, b4, b3, b2, b1, start, bump, Rec.empty]
  · simp [b5, b4, b3, b2, b1, start, bump, Rec.empty]
  · intro q h; simp [b5, b4, b3, b2, b1, start, bump, Rec.empty] at h
  · rintro ⟨_, h, _⟩; exact h
theorem mR1 : Made b5 b5.closed R1 0 b5.now := by
  refine next_made (tm := fun _ => 0) (rl := fun _ => 0) ?_ ?_ ?_ ?_ ?_ ?_ (Or.inl fun _ h => h)
  · intro m h
    have h : m = 0 ∨ m = 1 ∨ m = 3 := by revert m; decide
    rcases h with rfl | rfl | rfl <;> simp [b5, b4, b3, b2, b1, start, bump, cR1]
  · simp [Quorum, total, wt]
  · simp [wt]
  · simp [wt]
  · intro p e a; simp [b5, b4, b3, b2, b1, start, bump]; try omega
  · intro p; simp [b5, b4, b3, b2, b1, start, bump, Rec.empty]
def b6 : State N2 := { b5 with
  closed := b5.closed + 1
  rcd := fun j => if j = b5.closed + 1 then R1 else b5.rcd j
  made := fun j => if j = b5.closed + 1 then b5.now else b5.made j
  clock := fun j => if j = b5.closed + 1 then 0 else b5.clock j }
def b7 : State N2 := { b6 with
  report := fun e' m' c' t' r' => b6.report e' m' c' t' r' ∨ (e' = b6.cur (0 : Fin 4) ∧ m' = (0 : Fin 4) ∧ c' = (fun p => Voted b6 (b6.cur (0 : Fin 4)) (0 : Fin 4) p) ∧ t' = 0 ∧ r' = b6.now)
  cur := bump b6 (0 : Fin 4) }
def b8 : State N2 := { b7 with
  report := fun e' m' c' t' r' => b7.report e' m' c' t' r' ∨ (e' = 2 ∧ m' = (3 : Fin 4) ∧ c' = (fun _ => False) ∧ t' = 0 ∧ r' = b7.now) }
def b9 : State N2 := { b8 with
  vote := fun e' m' p' t' => b8.vote e' m' p' t' ∨ (e' = 2 ∧ m' = (3 : Fin 4) ∧ p' = true ∧ t' = 120) }
def b10 : State N2 := { b9 with
  now := 120 }
def b11 : State N2 := { b10 with
  vote := fun e' m' p' t' => b10.vote e' m' p' t' ∨ (e' = b10.cur (1 : Fin 4) ∧ m' = (1 : Fin 4) ∧ p' = true ∧ t' = 120) }
def b12 : State N2 := { b11 with
  vote := fun e' m' p' t' => b11.vote e' m' p' t' ∨ (e' = b11.cur (2 : Fin 4) ∧ m' = (2 : Fin 4) ∧ p' = true ∧ t' = 120) }
def ba : State N2 := { b12 with
  accepted := fun p' e' a' => b12.accepted p' e' a' ∨ (p' = true ∧ e' = 2 ∧ a' = b12.now) }
def b13 : State N2 := { ba with
  kept := fun p' e' a' => ba.kept p' e' a' ∨ (p' = true ∧ e' = 2 ∧ a' = ba.now) }
def b14 : State N2 := { b13 with
  report := fun e' m' c' t' r' => b13.report e' m' c' t' r' ∨ (e' = b13.cur (2 : Fin 4) ∧ m' = (2 : Fin 4) ∧ c' = (fun p => Voted b13 (b13.cur (2 : Fin 4)) (2 : Fin 4) p) ∧ t' = 120 ∧ r' = b13.now)
  cur := bump b13 (2 : Fin 4) }
theorem r6 : Steps (start N2) b6 := .step r5 (
  .close b5 R1 0 mR1)
theorem r7 : Steps (start N2) b7 := .step r6 (
  .report b6 (0 : Fin 4) 0 (by simp) (by simp [b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem r8 : Steps (start N2) b8 := .step r7 (
  .badReport b7 (3 : Fin 4) 2 (fun _ => False) 0 (by simp))
theorem r9 : Steps (start N2) b9 := .step r8 (
  .badVote b8 (3 : Fin 4) 2 true 120 (by simp))
theorem r10 : Steps (start N2) b10 := .step r9 (
  .tick b9 120 (by simp [b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem r11 : Steps (start N2) b11 := .step r10 (
  .vote b10 (1 : Fin 4) true 120 (by simp) trivial (by simp [b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near])
    (by intro q h; revert h; cases q <;> simp [Voted, Rival, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump])
    (by intro q e he h; revert he h; cases q <;> simp [Voted, Rival, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump] <;> omega) (fun _ _ => Or.inl trivial))
theorem r12 : Steps (start N2) b12 := .step r11 (
  .vote b11 (2 : Fin 4) true 120 (by simp) trivial (by simp [b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near])
    (by intro q h; revert h; cases q <;> simp [Voted, Rival, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump])
    (by intro q e he h; revert he h; cases q <;> simp [Voted, Rival, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump] <;> omega) (fun _ _ => Or.inl trivial))
theorem cnt : Count b12 (fun m => ∃ a, b12.vote 2 m true a ∧ Near a 120 N2.D) 2 true :=
  ⟨trivial, by decide, by simp [Quorum, total, wt, Near, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump],
    Or.inr ⟨0, rfl, Nat.zero_le _, ⟨by intro n _; simp [b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Rec.empty], by intro q n _ _; simp [b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Rec.empty]⟩, trivial, by simp [Quorum, total, wt, Near, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]⟩⟩
theorem ra : Steps (start N2) ba := .step r12 (
  .accept b12 true 2 120 (by simp [b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) cnt)
theorem r13 : Steps (start N2) b13 := .step ra (.keep ba true 2
  (Count.ext (Ext.refl ba) (fun _ h => by obtain ⟨a, h, _⟩ := h; exact Or.inl ⟨a, h⟩) cnt))
theorem r14 : Steps (start N2) b14 := .step r13 (
  .report b13 (2 : Fin 4) 120 (by simp) (by simp [b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem b14_closed : b14.closed = 1 := by simp [b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
theorem b14_rcd : b14.rcd 1 = R1 := by simp [b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
def cR2 (m : Fin 4) : Bool → Prop := if m = 0 then (fun p => Voted b6 (b6.cur (0 : Fin 4)) (0 : Fin 4) p) else if m = 2 then (fun p => Voted b13 (b13.cur (2 : Fin 4)) (2 : Fin 4) p) else fun _ => False
def R2 : Rec N2 := next b14 (fun m : Fin 4 => m ≠ 1) cR2 (fun _ => False)
theorem R2_spent (p : Bool) : ¬ R2.spent p := by show ¬ (b14.rcd b14.closed).spent p; rw [b14_closed, b14_rcd]; exact R1_spent p
theorem R2_ver (n : Unit) : R2.ver n = 0 := by simp only [R2, next, b14_closed, b14_rcd, R1_ver, if_false]
theorem keep2 (p : Bool) : heldNext b14 (fun m : Fin 4 => m ≠ 1) cR2 p := by
  unfold heldNext; rw [b14_closed, b14_rcd]
  exact ⟨Or.inl (R1_held p), fun n _ => (R1_ver n).symm, R1_spent p, fun q h => absurd h (R1_spent q)⟩
theorem R2_held (p : Bool) : R2.held p := ⟨keep2 p, by rintro ⟨_, h, _⟩; exact h⟩
theorem mR2 : Made b14 b14.closed R2 0 b14.now := by
  refine next_made (tm := fun m : Fin 4 => if m = 2 then 120 else 0) (rl := fun m : Fin 4 => if m = 2 then 120 else 0) ?_ ?_ ?_ ?_ ?_ ?_ (Or.inl fun _ h => h)
  · intro m h
    have h : m = 0 ∨ m = 2 ∨ m = 3 := by revert m; decide
    rcases h with rfl | rfl | rfl <;> simp [b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, cR2]
  · simp [Quorum, total, wt]
  · simp [wt]
  · simp [wt]
  · intro p e a; simp [b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]; try omega
  · intro p; rw [b14_closed, b14_rcd]; exact R1_spent p
def b15 : State N2 := { b14 with
  closed := b14.closed + 1
  rcd := fun j => if j = b14.closed + 1 then R2 else b14.rcd j
  made := fun j => if j = b14.closed + 1 then b14.now else b14.made j
  clock := fun j => if j = b14.closed + 1 then 0 else b14.clock j }
def b16 : State N2 := { b15 with
  now := 168 }
def b17 : State N2 := { b16 with
  report := fun e' m' c' t' r' => b16.report e' m' c' t' r' ∨ (e' = b16.cur (0 : Fin 4) ∧ m' = (0 : Fin 4) ∧ c' = (fun p => Voted b16 (b16.cur (0 : Fin 4)) (0 : Fin 4) p) ∧ t' = 168 ∧ r' = b16.now)
  cur := bump b16 (0 : Fin 4) }
def b18 : State N2 := { b17 with
  report := fun e' m' c' t' r' => b17.report e' m' c' t' r' ∨ (e' = b17.cur (2 : Fin 4) ∧ m' = (2 : Fin 4) ∧ c' = (fun p => Voted b17 (b17.cur (2 : Fin 4)) (2 : Fin 4) p) ∧ t' = 168 ∧ r' = b17.now)
  cur := bump b17 (2 : Fin 4) }
def b19 : State N2 := { b18 with
  report := fun e' m' c' t' r' => b18.report e' m' c' t' r' ∨ (e' = 3 ∧ m' = (3 : Fin 4) ∧ c' = (fun _ => False) ∧ t' = 168 ∧ r' = b18.now) }
theorem r15 : Steps (start N2) b15 := .step r14 (
  .close b14 R2 0 mR2)
theorem r16 : Steps (start N2) b16 := .step r15 (
  .tick b15 168 (by simp [b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem r17 : Steps (start N2) b17 := .step r16 (
  .report b16 (0 : Fin 4) 168 (by simp) (by simp [b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem r18 : Steps (start N2) b18 := .step r17 (
  .report b17 (2 : Fin 4) 168 (by simp) (by simp [b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]) (by simp [b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, Near]))
theorem r19 : Steps (start N2) b19 := .step r18 (
  .badReport b18 (3 : Fin 4) 3 (fun _ => False) 168 (by simp))
theorem b19_closed : b19.closed = 2 := by simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
theorem b19_rcd : b19.rcd 2 = R2 := by simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
theorem b19_rcd1 : b19.rcd 1 = R1 := by simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
theorem b19_clock : b19.clock 2 = 0 := by simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]
def cR3 (m : Fin 4) : Bool → Prop := if m = 0 then (fun p => Voted b16 (b16.cur (0 : Fin 4)) (0 : Fin 4) p) else if m = 2 then (fun p => Voted b17 (b17.cur (2 : Fin 4)) (2 : Fin 4) p) else fun _ => False
def R3 : Rec N2 := next b19 (fun m : Fin 4 => m ≠ 1) cR3 (fun _ => True)
theorem keep3 (p : Bool) : heldNext b19 (fun m : Fin 4 => m ≠ 1) cR3 p := by
  unfold heldNext; rw [b19_closed, b19_rcd]
  exact ⟨Or.inl (R2_held p), fun n _ => (R2_ver n).symm, R2_spent p, fun q h => absurd h (R2_spent q)⟩
theorem free3 : FreeOK b19 1 b19.closed 168 (fun _ => True) (heldNext b19 (fun m : Fin 4 => m ≠ 1) cR3) := by
  rw [b19_closed]
  refine ⟨by decide, by decide, ?_, fun _ _ _ _ _ _ _ => trivial, ?_, ?_, ?_⟩
  · intro n _; rw [b19_rcd1]
    exact .two (p := true) (q := false) (R1_held true) (R1_held false) (by decide) trivial trivial
  · intro j h1 h2
    have : j = 1 ∨ j = 2 := by omega
    rcases this with rfl | rfl
    · exact ⟨fun _ _ => rfl, fun _ _ => Iff.rfl⟩
    · rw [b19_rcd1, b19_rcd]
      exact ⟨fun n _ => (R2_ver n).trans (R1_ver n).symm, fun p _ => ⟨fun _ => R1_held p, fun _ => R2_held p⟩⟩
  · intro p _; rw [b19_rcd]; exact ⟨fun _ => R2_held p, fun _ => keep3 p⟩
  · refine ⟨?_, fun _ _ _ _ _ h => h.elim⟩; show b19.clock 2 + 168 ≤ 168; rw [b19_clock]; decide
theorem R3_ver (n : Unit) : R3.ver n = 1 := by simp only [R3, next, b19_closed, b19_rcd, R2_ver, if_true]
theorem mR3 : Made b19 b19.closed R3 168 b19.now := by
  refine next_made (tm := fun _ => 168) (rl := fun _ => 168) ?_ ?_ ?_ ?_ ?_ ?_ (Or.inr ⟨1, free3⟩)
  · intro m h
    have h : m = 0 ∨ m = 2 ∨ m = 3 := by revert m; decide
    rcases h with rfl | rfl | rfl <;> simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, cR3]
  · simp [Quorum, total, wt]
  · simp [wt]
  · simp [wt]
  · intro p e a; simp [b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump]; try omega
  · intro p; rw [b19_closed, b19_rcd]; exact R2_spent p
def b20 : State N2 := { b19 with
  closed := b19.closed + 1
  rcd := fun j => if j = b19.closed + 1 then R3 else b19.rcd j
  made := fun j => if j = b19.closed + 1 then b19.now else b19.made j
  clock := fun j => if j = b19.closed + 1 then 168 else b19.clock j }
theorem r20 : Steps (start N2) b20 := .step r19 (
  .close b19 R3 168 mR3)
end Run2

theorem paper_week_can_rob : A1 N2 ∧ N2.S + N2.D + 4 * N2.c < N2.W ∧
    ∃ s : State N2, Reach s ∧ s.accepted (true : Bool) 2 120 ∧ s.kept (true : Bool) 2 120 ∧ s.now < 120 + N2.S ∧
      s.closed = 3 ∧ N2.ver (true : Bool) () < (s.rcd 3).ver () := by
  refine ⟨fun e => by simp [wt, total], by decide, Run2.b20, Run2.r20, ?_, ?_, ?_, ?_, ?_⟩
  all_goals open Run2 in simp [b20, b19, b18, b17, b16, b15, b14, b13, ba, b12, b11, b10, b9, b8, b7, b6, b5, b4, b3, b2, b1, start, bump, R3_ver]

end
end Vote
