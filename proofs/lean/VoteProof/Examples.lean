import VoteProof.Main
/-! Runs of the machine, step by step. They show that the theorems speak about something that can happen,
and that two rules of the paper are weaker than the paper says. -/

namespace Vote
open Classical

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
  c := c
  D := D
  S := S
  W := W
  lag := lag

variable {N : Net}

/-- The record that the rules S2 and S3 give for chosen reports `inc`, `cont`, with no counts shown. -/
def next (s : State N) (inc : N.Member → Prop) (cont : N.Member → N.Pay → Prop) (Q : N.Note → Prop) : Rec N where
  ver := fun n => (s.rcd s.closed).ver n + if Q n then 1 else 0
  spent := (s.rcd s.closed).spent
  held := fun p => (((s.rcd s.closed).held p ∨ (Chance s s.closed p ∧ ∃ m, inc m ∧ cont m p)) ∧
    Matches (s.rcd s.closed) p ∧ ¬ (s.rcd s.closed).spent p ∧ ∀ q, (s.rcd s.closed).spent q → ¬ Rival q p) ∧ ¬ Touches Q p

/-- `next` without a freeing is a correct record. -/
theorem next_made {s : State N} {inc : N.Member → Prop} {cont : N.Member → N.Pay → Prop} {tm rl : N.Member → Nat} {T : Nat}
    (h1 : ∀ m, inc m → s.report (s.closed + 1) m (cont m) (tm m) (rl m) ∧ rl m ≤ s.now)
    (h2 : Quorum (N.L (s.closed + 1)) inc)
    (h3 : wt (N.L (s.closed + 1)) inc ≤ 2 * wt (N.L (s.closed + 1)) (fun m => inc m ∧ tm m ≤ T))
    (h4 : wt (N.L (s.closed + 1)) inc ≤ 2 * wt (N.L (s.closed + 1)) (fun m => inc m ∧ T ≤ tm m))
    (h5 : ∀ p e a, s.accepted p e a → s.now ≤ a + N.S) :
    Made s s.closed (next s inc cont (fun _ => False)) T s.now := by
  refine ⟨inc, cont, tm, rl, fun _ => False, fun _ => False, _, h1, h2, h3, h4, fun _ h => h.elim, ?_, ?_, fun _ => Iff.rfl,
    fun _ => Iff.rfl, ?_, ?_, Or.inl fun _ h => h⟩
  · intro p e a h h' _; have := h5 p e a h; omega
  · intro p; simp [next]
  · intro n; simp [next]
  · rintro p ⟨_, h, _⟩; exact h.elim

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
  cur := fun m' => if m' = (3 : Fin 4) then a3.cur (3 : Fin 4) + 1 else a3.cur m' }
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
  · simp [Voted, a3, a2, a1, start]
  · exact id

theorem r1_empty : (∀ n, r1.ver n = 0) ∧ (∀ p, ¬ r1.held p) ∧ ∀ p, ¬ r1.spent p := by
  refine ⟨fun n => ?_, fun p => ?_, fun p => ?_⟩
  · simp [r1, next, a6, a5, a4, a3, a2, a1, start, Rec.empty]
  · rintro ⟨⟨h | ⟨_, m, _, h⟩, _⟩, _⟩
    · simp [a6, a5, a4, a3, a2, a1, start, Rec.empty] at h
    · exact noCont m p h
  · simp [r1, next, a6, a5, a4, a3, a2, a1, start, Rec.empty]

theorem r1_permits (p : Bool) : Permits r1 p :=
  ⟨fun n _ => (r1_empty.1 n).symm, fun q _ _ _ => ⟨fun h => absurd h (r1_empty.2.1 q), r1_empty.2.2 q⟩⟩

theorem made : Made a6 a6.closed r1 0 a6.now := by
  refine next_made (tm := fun _ => 0) (rl := fun _ => 0) ?_ ?_ ?_ ?_ ?_
  · intro m h
    have h : m = 1 ∨ m = 2 ∨ m = 3 := by revert m; decide
    rcases h with rfl | rfl | rfl <;> simp [a6, a5, a4, a3, a2, a1, start, cont]
  · simp [Quorum, total, wt]
  · simp [wt]
  · simp [wt]
  · intro p e a h; exact h.elim

theorem reach : Reach a10 := by
  have b1 : Steps (start N1) a1 := .step (.refl _) (.vote (start N1) (0 : Fin 4) true 0 (by simp) trivial (by simp [start]) (by simp [Near, start])
    (by intro q h; simp [Voted, start] at h) (by intro q e _ h; simp [Voted, start] at h) (fun _ _ => Or.inl trivial))
  have b2 : Steps (start N1) a2 := .step b1 (.badVote a1 (1 : Fin 4) 1 true 0 (by simp))
  have b3 : Steps (start N1) a3 := .step b2 (.badVote a2 (2 : Fin 4) 1 true 0 (by simp))
  have b4 : Steps (start N1) a4 := .step b3 (.report a3 (3 : Fin 4) 0 (by simp) (by simp [a3, a2, a1, start]) (by simp [Near, a3, a2, a1, start]))
  have b5 : Steps (start N1) a5 := .step b4 (.badReport a4 (1 : Fin 4) 1 (fun _ => False) 0 (by simp))
  have b6 : Steps (start N1) a6 := .step b5 (.badReport a5 (2 : Fin 4) 1 (fun _ => False) 0 (by simp))
  have b7 : Steps (start N1) a7 := .step b6 (.close a6 r1 0 made)
  have b8 : Steps (start N1) a8 := .step b7 (.vote a7 (3 : Fin 4) false 0 (by simp) trivial (by simp [a7, a6, a5, a4, a3, a2, a1, start])
    (by simp [Near, a7, a6, a5, a4, a3, a2, a1, start])
    (by intro q h; simp [Voted, a7, a6, a5, a4, a3, a2, a1, start] at h)
    (by intro q e _ h; simp [Voted, a7, a6, a5, a4, a3, a2, a1, start] at h) (fun _ _ => Or.inl trivial))
  have b9 : Steps (start N1) a9 := .step b8 (.badVote a8 (1 : Fin 4) 2 false 0 (by simp))
  exact .step b9 (.badVote a9 (2 : Fin 4) 2 false 0 (by simp))

theorem votes {e m p} (h : Voted a10 e m p) : (e = 1 ∧ p = true) ∨ (e = 2 ∧ p = false) := by
  simp only [Voted, a10, a9, a8, a7, a6, a5, a4, a3, a2, a1, start] at h
  rcases h with ⟨t, h⟩ | ⟨c, t, r, h, h'⟩
  · simp at h; omega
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
  · refine ⟨by decide, ?_, Or.inl ⟨0, rfl, Nat.zero_le _, ?_⟩⟩
    · simp [Quorum, total, wt, Voted, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start]
    · constructor <;> simp [Matches, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start, Rec.empty]
  · refine ⟨by decide, ?_, Or.inl ⟨1, rfl, ?_, ?_⟩⟩
    · simp [Quorum, total, wt, Voted, Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start]
    · simp [Run1.a10, Run1.a9, Run1.a8, Run1.a7]
    · have : Run1.a10.rcd 1 = Run1.r1 := by simp [Run1.a10, Run1.a9, Run1.a8, Run1.a7, Run1.a6, Run1.a5, Run1.a4, Run1.a3, Run1.a2, Run1.a1, start]
      rw [this]; exact Run1.r1_permits false
  · intro e m x y hx hy h
    rcases Run1.votes hx with ⟨a, b⟩ | ⟨a, b⟩ <;> rcases Run1.votes hy with ⟨c, d⟩ | ⟨c, d⟩
    · exact h.1 (b.trans d.symm)
    · omega
    · omega
    · exact h.1 (b.trans d.symm)

end Vote
