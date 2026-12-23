import VoteProof.Law
/-! No false alarm: every block that the ledger makes by its own rules passes `check_block`.
`Opened` is what the ledger does before the transactions (`open_block`), `Act` every single movement of money after that, as in
crates/bhram-ledger (transactions.rs, module.rs, closing.rs, emergency.rs). A real transaction is a few of these in a row:
a transfer is `take`, `give` and `fee`; a module's exit is `release` and `fee`. -/

namespace Vote.Law
variable {W : World}

def upd {α : Type} (f : Nat → α) (i : Nat) (v : α) : Nat → α := fun j => if j = i then v else f j

theorem sum_upd {α : Type} (g : Nat → α → Nat) (f : Nat → α) (i : Nat) (v : α) : ∀ n, i < n →
    sumN (fun j => g j (upd f i v j)) n + g i (f i) = sumN (fun j => g j (f j)) n + g i v := by
  have same : ∀ n, n ≤ i → sumN (fun j => g j (upd f i v j)) n = sumN (fun j => g j (f j)) n := by
    intro n; induction n with
    | zero => intro _; rfl
    | succ n ih =>
      intro h
      have e : ¬ n = i := by omega
      have e' : upd f i v n = f n := if_neg e
      simp only [sumN]; rw [ih (by omega), e']
  intro n
  induction n with
  | zero => intro h; omega
  | succ n ih =>
    intro h
    simp only [sumN]
    by_cases e : n = i
    · subst e
      rw [same n (Nat.le_refl _)]
      have : upd f n v n = v := if_pos rfl
      rw [this]; omega
    · have := ih (by omega)
      have e' : upd f i v n = f n := if_neg e
      rw [e']; omega

theorem tot_upd {f : Nat → Nat} {h v : Nat} (hh : h < W.holds) : tot W (upd f h v) + f h = tot W f + v :=
  sum_upd (fun _ x => x) f h v W.holds hh

theorem owner_upd {f : Nat → Nat} {o h v : Nat} (hh : h < W.holds) :
    ofOwner W o (upd f h v) + (if W.own h = o then f h else 0) = ofOwner W o f + if W.own h = o then v else 0 :=
  sum_upd (fun j x => if W.own j = o then x else 0) f h v W.holds hh

/-- A module after `α` came in, `β` left and `γ` was burned or insured, with `w` waiting. -/
def Mod.moved (m : Mod) (α β γ w : Nat) : Mod :=
  { m with bucket := m.bucket + α - β - γ, waiting := w, meter := { m.meter with had := m.meter.had + α, left := m.meter.left + β, sunk := m.meter.sunk + γ } }

/-- The ledger lets money leave (`Meter::leave`, `ModuleState::take`) only within the day's rate and what is free. -/
structure May (W : World) (m : Mod) (α β γ w : Nat) : Prop where
  there : m.there = true
  room : w + β + γ ≤ m.bucket + α
  rate : β = 0 ∨ m.meter.left + β ≤ allowance W (m.meter.had + α)

/-- The sums over all modules after one of them moved. -/
theorem mods_move {t : Nat} {b a : Nat → Mod} (ok : ∀ i, (a i).there = true → ModOk W t (b i) (a i)) {i α β γ w : Nat} (hi : i < W.slots)
    (m : May W (a i) α β γ w) : let a' := upd a i ((a i).moved α β γ w)
    buckets W a' + β + γ = buckets W a + α ∧ cameIn W t b a' = cameIn W t b a + α ∧ leftNow W t b a' = leftNow W t b a + β ∧
    sunkNow W t b a' = sunkNow W t b a + γ ∧ (∀ j, (a' j).there = (a j).there) ∧ ∀ j, (a' j).there = true → ModOk W t (b j) (a' j) := by
  intro a'
  have o := ok i m.there
  have mt : ((a i).moved α β γ w).there = true := m.there
  have h1 : buckets W a' + (a i).size = buckets W a + ((a i).moved α β γ w).size := sum_upd (fun _ (x : Mod) => x.size) a i ((a i).moved α β γ w) W.slots hi
  have h2 : cameIn W t b a' + _ = cameIn W t b a + _ := sum_upd (fun j (x : Mod) => if x.there = true then x.meter.had - ((b j).start W t).had else 0) a i ((a i).moved α β γ w) W.slots hi
  have h3 : leftNow W t b a' + _ = leftNow W t b a + _ := sum_upd (fun j (x : Mod) => if x.there = true then x.meter.left - ((b j).start W t).left else 0) a i ((a i).moved α β γ w) W.slots hi
  have h4 : sunkNow W t b a' + _ = sunkNow W t b a + _ := sum_upd (fun j (x : Mod) => if x.there = true then x.meter.sunk - ((b j).start W t).sunk else 0) a i ((a i).moved α β γ w) W.slots hi
  have r := m.room; have q1 := o.had; have q2 := o.left; have q3 := o.sunk
  dsimp only at h2 h3 h4
  unfold Mod.size at h1
  rw [if_pos m.there, if_pos mt] at h1 h2 h3 h4
  dsimp only [Mod.moved] at h1 h2 h3 h4
  refine ⟨by omega, by omega, by omega, by omega, ?_, ?_⟩
  · intro j; by_cases e : j = i
    · subst e; show (upd a j _ j).there = _; simp [upd, Mod.moved]
    · show (upd a i _ j).there = _; simp [upd, e]
  · intro j hj
    by_cases e : j = i
    · subst e
      have e' : a' j = (a j).moved α β γ w := if_pos rfl
      rw [e']
      have z := o.rest
      refine ⟨by simp only [Mod.moved]; omega, o.today, by simp only [Mod.moved]; omega, by simp only [Mod.moved]; omega,
        by simp only [Mod.moved]; omega, by simp only [Mod.moved]; omega, ?_, o.exits⟩
      simp only [Mod.moved]
      have mono : allowance W (a j).meter.had ≤ allowance W ((a j).meter.had + α) := by
        unfold allowance
        have : (a j).meter.had * 1000 / 10000 ≤ ((a j).meter.had + α) * 1000 / 10000 := Nat.div_le_div_right (Nat.mul_le_mul_right _ (Nat.le_add_right _ _))
        omega
      rcases m.rate with q | q
      · subst q; exact Nat.le_trans o.rate mono
      · exact q
    · have e' : a' j = a j := if_neg e
      rw [e'] at hj ⊢; exact ok j hj

/-! ### What the ledger does -/

/-- Before the transactions. The meters of a new day are rolled; at the end of an epoch the fees are shared and new coins made:
`m` new coins, `paid` of the fees, `kept h` of both together straight into a bond. -/
structure Opening (W : World) where
  time : Nat
  ends : Bool
  m : Nat
  paid : Nat
  kept : Nat → Nat

structure OpenOk (W : World) (b : Books W.Note) (p : Opening W) : Prop where
  time : b.time < p.time
  emission : p.m ≤ most W b
  cap : b.issued + p.m ≤ CAP
  paid : p.paid ≤ b.fees * 4 / 10
  kept : tot W p.kept ≤ p.m + p.paid
  quiet : p.ends = false → p.m = 0 ∧ p.paid = 0 ∧ ∀ h, p.kept h = 0

def noBlock (W : World) : Block W :=
  ⟨fun _ => False, fun _ => 0, fun _ => 0, fun _ => False, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, fun _ => 0, 0⟩

def rolled (W : World) (t : Nat) (m : Mod) : Mod := if m.there = true then { m with meter := m.start W t } else m

def openBooks (b : Books W.Note) (p : Opening W) : Books W.Note :=
  { b with
    time := p.time
    epoch := if p.ends then b.epoch + 1 else b.epoch
    issued := b.issued + p.m
    minted := b.minted + p.m
    fees := if p.ends then 0 else b.fees
    insurance := b.insurance + if p.ends then b.fees / 10 else 0
    burned := b.burned + if p.ends then b.fees - b.fees / 10 - p.paid else 0
    bonds := b.bonds + tot W p.kept
    amt := fun h => b.amt h + p.kept h
    notes := b.notes + (p.m + p.paid - tot W p.kept)
    mods := fun i => rolled W p.time (b.mods i) }

def openBlock (b : Books W.Note) (p : Opening W) : Block W :=
  { noBlock W with
    made := p.m + p.paid - tot W p.kept
    feesInsured := if p.ends then b.fees / 10 else 0
    feesBurned := if p.ends then b.fees - b.fees / 10 - p.paid else 0 }

/-- One movement of money, by the ledger's rules: from (what the block did so far, books) to the next. -/
inductive Act (W : World) : Block W × Books W.Note → Block W × Books W.Note → Prop
  /-- Notes are spent; the script gate and the signatures allow it. -/
  | take (x a) (G : W.Note → Prop) : Act W (x, a) ({ x with spends := fun n => x.spends n ∨ G n }, { a with has := fun n => a.has n ∧ ¬ G n })
  | give (x a) (N : W.Note → Prop) : Act W (x, a) (x, { a with has := fun n => a.has n ∨ N n })
  | fee (x a) (v) : v ≤ a.notes → Act W (x, a) ({ x with feesIn := x.feesIn + v }, { a with notes := a.notes - v, fees := a.fees + v })
  /-- `Bond`, `Stake`: also for a validator nobody knew before. -/
  | bond (x a h v) : h < W.holds → v ≤ a.notes → Act W (x, a)
      ({ x with put := upd x.put h (x.put h + v), fresh := fun k => x.fresh k ∨ k = h },
       { a with notes := a.notes - v, bonds := a.bonds + v, amt := upd a.amt h (a.amt h + v), known := fun k => a.known k ∨ k = h })
  | withdraw (x a h v) : h < W.holds → v ≤ a.amt h → v ≤ a.bonds → Act W (x, a)
      ({ x with back := upd x.back h (x.back h + v) }, { a with notes := a.notes + v, bonds := a.bonds - v, amt := upd a.amt h (a.amt h - v) })
  /-- Evidence against a validator the ledger knows at this moment: all he has is burned. -/
  | slash (x a h) : h < W.holds → a.known h → W.proof h → a.amt h ≤ a.bonds → Act W (x, a)
      ({ x with lost := upd x.lost h (x.lost h + a.amt h) }, { a with burned := a.burned + a.amt h, bonds := a.bonds - a.amt h, amt := upd a.amt h 0 })
  | deposit (x a i v) : i < W.slots → May W (a.mods i) v 0 0 (a.mods i).waiting → v ≤ a.notes → Act W (x, a)
      ({ x with depIn := x.depIn + v }, { a with notes := a.notes - v, mods := upd a.mods i ((a.mods i).moved v 0 0 (a.mods i).waiting) })
  | release (x a i v) : i < W.slots → May W (a.mods i) 0 v 0 (a.mods i).waiting → Act W (x, a)
      ({ x with relOut := x.relOut + v }, { a with notes := a.notes + v, mods := upd a.mods i ((a.mods i).moved 0 v 0 (a.mods i).waiting) })
  /-- A payment the module makes by itself: `Cx::pay` (`w` as before) and `pay_due` (`w` smaller by `v`). -/
  | pay (x a i v w) : i < W.slots → May W (a.mods i) 0 v 0 w → Act W (x, a)
      ({ x with made := x.made + v }, { a with notes := a.notes + v, mods := upd a.mods i ((a.mods i).moved 0 v 0 w) })
  /-- Above the day's rate: it waits. -/
  | wait (x a i w) : i < W.slots → May W (a.mods i) 0 0 0 w → Act W (x, a) (x, { a with mods := upd a.mods i ((a.mods i).moved 0 0 0 w) })
  | burn (x a i v) : i < W.slots → May W (a.mods i) 0 0 v (a.mods i).waiting → Act W (x, a)
      ({ x with modBurned := x.modBurned + v }, { a with burned := a.burned + v, mods := upd a.mods i ((a.mods i).moved 0 0 v (a.mods i).waiting) })
  | insure (x a i v) : i < W.slots → May W (a.mods i) 0 0 v (a.mods i).waiting → Act W (x, a)
      ({ x with modInsured := x.modInsured + v }, { a with insurance := a.insurance + v, mods := upd a.mods i ((a.mods i).moved 0 0 v (a.mods i).waiting) })
  | fromInsurance (x a i v) : i < W.slots → May W (a.mods i) v 0 0 (a.mods i).waiting → v ≤ a.insurance → Act W (x, a)
      ({ x with toModules := x.toModules + v }, { a with insurance := a.insurance - v, mods := upd a.mods i ((a.mods i).moved v 0 0 (a.mods i).waiting) })
  | send (x a i j v) : i < W.slots → j < W.slots → i ≠ j → May W (a.mods i) 0 v 0 (a.mods i).waiting → May W (a.mods j) v 0 0 (a.mods j).waiting →
      Act W (x, a) (x, { a with mods := upd (upd a.mods i ((a.mods i).moved 0 v 0 (a.mods i).waiting)) j ((a.mods j).moved v 0 0 (a.mods j).waiting) })
  /-- A canary or a trap was opened: a quarter of the pool at most. -/
  | reward (x a v) : v * 4 ≤ a.insurance → Act W (x, a)
      ({ x with rewards := x.rewards + v, made := x.made + v, claims := x.claims + 1 }, { a with insurance := a.insurance - v, notes := a.notes + v })
  /-- New rules bring a module. -/
  | module (x a i E) : i < W.slots → (a.mods i).there = false → Act W (x, a)
      (x, { a with mods := upd a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ })

inductive Acts (W : World) : Block W × Books W.Note → Block W × Books W.Note → Prop
  | refl (s) : Acts W s s
  | step {s t u} : Acts W s t → Act W t u → Acts W s u

/-- What holds inside an honest block at every moment. -/
structure Fine (W : World) (b : Books W.Note) (s : Block W × Books W.Note) : Prop where
  law : Lawful W b s.1 s.2
  known : ∀ h, s.2.known h → b.known h ∨ s.1.fresh h

theorem sumN_add (f g : Nat → Nat) : ∀ n, sumN (fun h => f h + g h) n = sumN f n + sumN g n := by
  intro n; induction n with
  | zero => rfl
  | succ n ih => simp only [sumN, ih]; omega

theorem start_rolled (m : Mod) (t : Nat) (h : m.there = true) : (rolled W t m).meter = m.start W t ∧ (rolled W t m).size = m.size ∧
    (rolled W t m).there = true ∧ (rolled W t m).bucket = m.bucket ∧ (rolled W t m).waiting = m.waiting ∧ (rolled W t m).exits = m.exits := by
  simp [rolled, h, Mod.size]

/-- Books that also keep waiting money within the bucket and the last day's rate: every state of an honest ledger. -/
structure Tidy (W : World) (b : Books W.Note) : Prop extends Sound W b where
  waits : ∀ i, (b.mods i).there = true → (b.mods i).waiting ≤ (b.mods i).bucket
  rate : ∀ i, (b.mods i).there = true → (b.mods i).meter.left ≤ allowance W (b.mods i).meter.had

theorem open_fine {b : Books W.Note} (s : Tidy W b) {p : Opening W} (o : OpenOk W b p) : Fine W b (openBlock b p, openBooks b p) := by
  have z0 : tot W (fun _ => 0) = 0 := sumN_zero (fun _ => rfl) _
  have zo : ∀ o, ofOwner W o (fun _ => 0) = 0 := fun o => sumN_zero (fun _ => by split <;> rfl) _
  have there : ∀ i, (rolled W p.time (b.mods i)).there = (b.mods i).there := by
    intro i; unfold rolled; split <;> rfl
  have sz : ∀ i, (rolled W p.time (b.mods i)).size = (b.mods i).size := by
    intro i; unfold rolled; split <;> rfl
  have zero : ∀ g : Mod → Meter → Nat, (∀ m, g (rolled W p.time m) (m.start W p.time) = 0) →
      sumN (fun i => g (rolled W p.time (b.mods i)) ((b.mods i).start W p.time)) W.slots = 0 := fun g h => sumN_zero (fun i => h _) _
  have nz : ∀ m : Mod, m.there = true → (rolled W p.time m).meter = m.start W p.time := fun m h => (start_rolled m p.time h).1
  have nt : ∀ m : Mod, (rolled W p.time m).there = m.there := by intro m; unfold rolled; split <;> rfl
  have c0 : cameIn W p.time b.mods (fun i => rolled W p.time (b.mods i)) = 0 := zero (fun m k => if m.there = true then m.meter.had - k.had else 0)
    (fun m => by dsimp only; split
                 · rename_i h; rw [nt] at h; rw [nz m h]; exact Nat.sub_self _
                 · rfl)
  have l0 : leftNow W p.time b.mods (fun i => rolled W p.time (b.mods i)) = 0 := zero (fun m k => if m.there = true then m.meter.left - k.left else 0)
    (fun m => by dsimp only; split
                 · rename_i h; rw [nt] at h; rw [nz m h]; exact Nat.sub_self _
                 · rfl)
  have k0 : sunkNow W p.time b.mods (fun i => rolled W p.time (b.mods i)) = 0 := zero (fun m k => if m.there = true then m.meter.sunk - k.sunk else 0)
    (fun m => by dsimp only; split
                 · rename_i h; rw [nt] at h; rw [nz m h]; exact Nat.sub_self _
                 · rfl)
  have bk : buckets W (fun i => rolled W p.time (b.mods i)) = buckets W b.mods := by
    unfold buckets; simp only [sz]
  have am : tot W (fun h => b.amt h + p.kept h) = tot W b.amt + tot W p.kept := sumN_add _ _ _
  have wh := s.whole
  unfold Books.sum at wh
  have e1 := o.emission; have e2 := o.cap; have e3 := o.paid; have e4 := o.kept; have e5 := o.time
  refine ⟨⟨?_, fun n h g => absurd h g, fun i h => (there i).trans h, ?_, ?_, fun h g => absurd g (Nat.lt_irrefl 0)⟩, fun h g => Or.inl g⟩
  · cases hends : p.ends with
    | false =>
      obtain ⟨q1, q2, q3⟩ := o.quiet hends
      have q4 : tot W p.kept = 0 := sumN_zero q3 _
      have cl : closing b (openBooks b p) = 0 := by simp [closing, openBooks, hends]
      have er : earned b (openBlock b p) (openBooks b p) = 0 := by
        unfold earned; rw [cl]; simp only [openBooks, q1]; omega
      constructor
      case crossed => exact ⟨0, 0, 0, by simp [openBlock, openBooks, noBlock, z0, q4], Nat.zero_le _,
        by rw [er]; simp only [openBlock, noBlock]; omega, by simpa [openBlock, openBooks, noBlock] using c0, by simpa [openBlock, openBooks, noBlock] using l0⟩
      all_goals simp only [cl]
      all_goals simp only [openBlock, openBooks, noBlock, Books.sum, hends, bk, z0, k0, am, q1, q2, q4, Bool.false_eq_true, if_false, if_true, true_or]
      all_goals first | omega | trivial
    | true =>
      have ne : ¬ b.epoch + 1 = b.epoch := by omega
      have cl : closing b (openBooks b p) = b.fees := by simp [closing, openBooks, hends]
      have er : earned b (openBlock b p) (openBooks b p) = p.m + p.paid := by
        unfold earned; rw [cl]; simp only [openBlock, openBooks, hends, if_true]; omega
      constructor
      case crossed => exact ⟨tot W p.kept, 0, 0, by simp only [openBlock, openBooks, noBlock, z0]; omega, by rw [er]; exact e4,
        by rw [er]; simp only [openBlock, noBlock]; omega, by simpa [openBlock, openBooks, noBlock] using c0, by simpa [openBlock, openBooks, noBlock] using l0⟩
      all_goals simp only [cl]
      all_goals simp only [openBlock, openBooks, noBlock, Books.sum, hends, bk, z0, k0, am, if_true, if_neg ne]
      all_goals first | omega | exact Or.inr trivial
  · intro i h
    have h' : (b.mods i).there = true := (there i).symm.trans h
    obtain ⟨m1, m2, _, m4, m5, m6⟩ := start_rolled (W := W) (b.mods i) p.time h'
    have r := start_rest s.toSound i p.time
    have es : (b.mods i).size = (b.mods i).bucket := if_pos h'
    show ModOk W p.time (b.mods i) (rolled W p.time (b.mods i))
    refine ⟨by rw [m4, m5]; exact s.waits i h', ?_, by rw [m1, m4]; omega, by rw [m1]; exact Nat.le_refl _, by rw [m1]; exact Nat.le_refl _,
      by rw [m1]; exact Nat.le_refl _, ?_, fun _ k g => by rw [m6]; exact g⟩
    · rw [m1]; unfold Mod.start; split
      · rename_i g; exact g.2.symm
      · rfl
    · rw [m1]; unfold Mod.start; split
      · exact s.rate i h'
      · exact Nat.zero_le _
  · intro o'
    show ofOwner W o' b.amt + ofOwner W o' (fun _ => 0) ≤ ofOwner W o' (fun h => b.amt h + p.kept h) + ofOwner W o' (fun _ => 0) + ofOwner W o' (fun _ => 0)
    have : ofOwner W o' (fun h => b.amt h + p.kept h) = ofOwner W o' b.amt + ofOwner W o' p.kept := by
      unfold ofOwner; rw [← sumN_add]; congr 1; funext h; split <;> rfl
    rw [zo, this]; omega

theorem act_fine {b : Books W.Note} {s t : Block W × Books W.Note} (f : Fine W b s) (h : Act W s t) : Fine W b t := by
  obtain ⟨⟨T, G, K, M, O, P⟩, N⟩ := f
  obtain ⟨g, p, v0, c1, c2, c3, c4, c5⟩ := T.crossed
  have wh := T.whole
  unfold Books.sum at wh
  -- the scalar facts, once and for all
  have t1 := T.notes; have t2 := T.fees; have t3 := T.burned; have t4 := T.pool; have t5 := T.claimed; have t6 := T.sunk; have t7 := T.listed
  cases h with
  | take x a G' =>
    dsimp only at *
    refine ⟨⟨{ T with }, fun n h k => ?_, K, M, O, P⟩, N⟩
    by_cases e : a.has n
    · exact Or.inr (Classical.byContradiction fun z => k ⟨e, z⟩)
    · exact Or.inl (G n h e)
  | give x a N' => exact ⟨⟨{ T with }, fun n h k => G n h fun z => k (Or.inl z), K, M, O, P⟩, N⟩
  | fee x a v hv =>
    dsimp only at *
    refine ⟨⟨{ T with whole := ?_, notes := ?_, fees := ?_, crossed := ⟨g, p, v0, c1, c2, c3, c4, c5⟩ }, G, K, M, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · show a.fees + v + closing b a = b.fees + (x.feesIn + v); omega
  | bond x a h v hh hv =>
    dsimp only at *
    have u1 := tot_upd (W := W) (f := x.put) (v := x.put h + v) hh
    have u2 := tot_upd (W := W) (f := a.amt) (v := a.amt h + v) hh
    refine ⟨⟨{ T with whole := ?_, notes := ?_, listed := ?_, crossed := ⟨g, p, v0, ?_, c2, c3, c4, c5⟩ }, G, K, M, fun o => ?_, fun k z => ?_⟩, fun k z => ?_⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · dsimp only; omega
    · have := O o
      have w1 := owner_upd (W := W) (o := o) (f := x.put) (v := x.put h + v) hh
      have w2 := owner_upd (W := W) (o := o) (f := a.amt) (v := a.amt h + v) hh
      dsimp only at this ⊢
      by_cases e : W.own h = o
      · rw [if_pos e, if_pos e] at w1 w2; omega
      · rw [if_neg e, if_neg e] at w1 w2; omega
    · exact ⟨(P k z).1.elim Or.inl (fun q => Or.inr (Or.inl q)), (P k z).2⟩
    · rcases z with z | z
      · exact (N k z).elim Or.inl (fun q => Or.inr (Or.inl q))
      · exact Or.inr (Or.inr z)
  | withdraw x a h v hh hv hb =>
    dsimp only at *
    have u1 := tot_upd (W := W) (f := x.back) (v := x.back h + v) hh
    have u2 := tot_upd (W := W) (f := a.amt) (v := a.amt h - v) hh
    refine ⟨⟨{ T with whole := ?_, notes := ?_, listed := ?_, crossed := ⟨g, p, v0, ?_, c2, c3, c4, c5⟩ }, G, K, M, fun o => ?_, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · dsimp only; omega
    · have := O o
      have w1 := owner_upd (W := W) (o := o) (f := x.back) (v := x.back h + v) hh
      have w2 := owner_upd (W := W) (o := o) (f := a.amt) (v := a.amt h - v) hh
      dsimp only at this ⊢
      by_cases e : W.own h = o
      · rw [if_pos e, if_pos e] at w1 w2; omega
      · rw [if_neg e, if_neg e] at w1 w2; omega
  | slash x a h hh hk hp hb =>
    dsimp only at *
    have u1 := tot_upd (W := W) (f := x.lost) (v := x.lost h + a.amt h) hh
    have u2 := tot_upd (W := W) (f := a.amt) (v := 0) hh
    refine ⟨⟨{ T with whole := ?_, burned := ?_, listed := ?_, crossed := ⟨g, p, v0, ?_, c2, c3, c4, c5⟩ }, G, K, M, fun o => ?_, fun k z => ?_⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · dsimp only; omega
    · have := O o
      have w1 := owner_upd (W := W) (o := o) (f := x.lost) (v := x.lost h + a.amt h) hh
      have w2 := owner_upd (W := W) (o := o) (f := a.amt) (v := 0) hh
      dsimp only at this ⊢
      by_cases e : W.own h = o
      · rw [if_pos e, if_pos e] at w1 w2; omega
      · rw [if_neg e, if_neg e] at w1 w2; omega
    · by_cases e : k = h
      · subst e; exact ⟨N k hk, hp⟩
      · exact P k (by simpa [upd, e] using z)
  | deposit x a i v hi m hv =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, notes := ?_, sunk := n4.trans t6, crossed := ⟨g, p, v0, c1, c2, c3, ?_, ?_⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · dsimp only; omega
  | release x a i v hi m =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, notes := ?_, sunk := n4.trans t6, crossed := ⟨g, p, v0, c1, c2, c3, ?_, ?_⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · dsimp only; omega
  | pay x a i v w hi m =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, notes := ?_, sunk := n4.trans t6, crossed := ⟨g, p + v, v0, c1, c2, ?_, ?_, ?_⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · show x.made + v + g = earned b x a + x.rewards + (p + v); omega
    · dsimp only; omega
    · dsimp only; omega
  | wait x a i w hi m =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, sunk := n4.trans t6, crossed := ⟨g, p, v0, c1, c2, c3, n2.trans c4, n3.trans c5⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    simp only [Books.sum]; omega
  | burn x a i v hi m =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, burned := ?_, sunk := ?_, crossed := ⟨g, p, v0, c1, c2, c3, n2.trans c4, n3.trans c5⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
  | insure x a i v hi m =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, pool := ?_, claimed := ?_, sunk := ?_, crossed := ⟨g, p, v0, c1, c2, c3, n2.trans c4, n3.trans c5⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · exact Nat.le_trans t5 (Nat.mul_le_mul_right _ (by dsimp only; omega))
    · dsimp only; omega
  | fromInsurance x a i v hi m hv =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    refine ⟨⟨{ T with whole := ?_, pool := ?_, sunk := n4.trans t6, crossed := ⟨g, p, v0, c1, c2, c3, ?_, n3.trans c5⟩ }, G, fun j h => (n5 j).trans (K j h), n6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
  | send x a i j v hi hj ne m m' =>
    dsimp only at *
    obtain ⟨n1, n2, n3, n4, n5, n6⟩ := mods_move M hi m
    have ej : upd a.mods i ((a.mods i).moved 0 v 0 (a.mods i).waiting) j = a.mods j := if_neg (Ne.symm ne)
    have q := mods_move (b := b.mods) n6 hj (α := v) (β := 0) (γ := 0) (w := (a.mods j).waiting) (by rw [ej]; exact m')
    rw [ej] at q
    obtain ⟨r1, r2, r3, r4, r5, r6⟩ := q
    refine ⟨⟨{ T with whole := ?_, sunk := r4.trans (n4.trans t6), crossed := ⟨g, p, v0 + v, c1, c2, c3, ?_, ?_⟩ }, G,
      fun k h => (r5 k).trans ((n5 k).trans (K k h)), r6, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
  | reward x a v hv =>
    dsimp only at *
    refine ⟨⟨{ T with whole := ?_, notes := ?_, pool := ?_, claimed := ?_, crossed := ⟨g, p, v0, c1, c2, ?_, c4, c5⟩ }, G, K, M, O, P⟩, N⟩
    · simp only [Books.sum]; omega
    · dsimp only; omega
    · dsimp only; omega
    · show (x.rewards + v) * 4 ≤ (b.insurance + x.feesInsured + x.modInsured) * (x.claims + 1)
      rw [Nat.mul_add, Nat.mul_one]
      generalize (b.insurance + x.feesInsured + x.modInsured) * x.claims = z at t5 ⊢
      omega
    · show x.made + v + g = earned b x a + (x.rewards + v) + p; omega
  | module x a i E hi no =>
    dsimp only at *
    have h1 := sum_upd (fun _ (y : Mod) => y.size) a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ W.slots hi
    have nb : ¬ (b.mods i).there = true := fun h => by have := K i h; rw [no] at this; cases this
    have st : (b.mods i).start W a.time = ⟨a.time / W.dayMs, 0, 0, 0⟩ := by
      unfold Mod.start Mod.size; rw [if_neg (fun h => nb h.1), if_neg nb]
    have h2 := sum_upd (fun j (y : Mod) => if y.there = true then y.meter.had - ((b.mods j).start W a.time).had else 0) a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ W.slots hi
    have h3 := sum_upd (fun j (y : Mod) => if y.there = true then y.meter.left - ((b.mods j).start W a.time).left else 0) a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ W.slots hi
    have h4 := sum_upd (fun j (y : Mod) => if y.there = true then y.meter.sunk - ((b.mods j).start W a.time).sunk else 0) a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ W.slots hi
    simp only [Mod.size, no, st, if_true, Bool.false_eq_true, if_false, Nat.sub_self, Nat.add_zero] at h1 h2 h3 h4
    refine ⟨⟨{ T with whole := ?_, sunk := h4.trans t6, crossed := ⟨g, p, v0, c1, c2, c3, h2.trans c4, h3.trans c5⟩ }, G, fun j h => ?_, fun j h => ?_, O, P⟩, N⟩
    · simp only [Books.sum, buckets, Mod.size] at wh ⊢; rw [h1]; exact wh
    · show (upd a.mods i _ j).there = true
      by_cases e : j = i
      · simp [upd, e]
      · simp only [upd, if_neg e]; exact K j h
    · by_cases e : j = i
      · subst e
        have e' : upd a.mods j ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ j = ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ := if_pos rfl
        show ModOk W a.time _ (upd a.mods j _ j)
        rw [e']
        exact ⟨Nat.le_refl _, rfl, rfl, by rw [st]; exact Nat.le_refl _, by rw [st]; exact Nat.le_refl _, by rw [st]; exact Nat.le_refl _, Nat.zero_le _, fun h => absurd h nb⟩
      · have e' : upd a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ j = a.mods j := if_neg e
        have h : (upd a.mods i ⟨true, 0, 0, ⟨a.time / W.dayMs, 0, 0, 0⟩, E⟩ j).there = true := h
        rw [e'] at h
        show ModOk W a.time _ (upd a.mods i _ j)
        rw [e']; exact M j h

/-- **No false alarm.** Whatever honest blocks do, in whatever order and mixture, `check_block` lets them pass; and the books they leave
are again such that the next honest block passes. -/
theorem honest_blocks_pass {b : Books W.Note} (s : Tidy W b) {p : Opening W} (o : OpenOk W b p) {x : Block W} {a : Books W.Note}
    (h : Acts W (openBlock b p, openBooks b p) (x, a)) : Lawful W b x a ∧ Tidy W a := by
  have key : ∀ u v, Acts W u v → Fine W b u → Fine W b v := by
    intro u v h; induction h with
    | refl => exact id
    | step _ h ih => exact fun f => act_fine (ih f) h
  have f := key _ _ h (open_fine s o)
  exact ⟨f.law, { toSound := f.law.sound, waits := fun i h => (f.law.mods i h).waits, rate := fun i h => (f.law.mods i h).rate }⟩

/-! ### The false alarm of 1ffde87 -/

abbrev W2 : World := ⟨Unit, 0, 1, fun _ => 0, fun _ => True, 86400000, 600000, 31536000000, 1000000000⟩
def e0 : Books Unit := ⟨1, 0, 900, 0, 0, 900, 0, 0, 0, fun _ => ⟨false, 0, 0, ⟨0, 0, 0, 0⟩, fun _ => False⟩, fun _ => True, fun _ => 0, fun _ => False⟩

/-- An honest block in which a validator is punished whose key was NOT known before the block: he bonded in it and was caught in it.
1ffde87 looked the key up only in the state before, and refused the block. -/
theorem caught_in_the_same_block : Tidy W2 e0 ∧ ∃ p x a, OpenOk W2 e0 p ∧ Acts W2 (openBlock e0 p, openBooks e0 p) (x, a) ∧ 0 < x.lost 0 ∧ ¬ e0.known 0 := by
  refine ⟨⟨⟨by decide, by decide, fun i h => by simp [e0] at h⟩, fun i h => by simp [e0] at h, fun i h => by simp [e0] at h⟩,
    ⟨2, false, 0, 0, fun _ => 0⟩, _, _, ⟨by decide, by decide, by decide, by decide, by decide, fun _ => ⟨rfl, rfl, fun _ => rfl⟩⟩,
    .step (.step (.refl _) (.bond _ _ 0 900 (by decide) (by decide))) (.slash _ _ 0 (by decide) (Or.inr rfl) trivial (by decide)), by decide, fun h => h⟩

end Vote.Law
