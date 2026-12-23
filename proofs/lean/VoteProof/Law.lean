/-! The money laws of the law kernel, as `bhram_law::check_block` checks them (docs/LAW-KERNEL.md and
crates/bhram-law/src/money.rs on branch `lawkernel`, 1ffde87 with the look-up of new keys that followed it). A main network, not a zone.
All numbers are whole micro. The rules in force may do ANYTHING; a block stands only if it is `Lawful`.
`Law` asks what follows from that alone. `LawHonest` asks the other question: is every honest block lawful? -/

namespace Vote.Law

/-- Sums do not overflow in the program (128 bits); overflow is not modelled. -/
def CAP : Nat := 369000000 * 1000000

def sumN (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => f n + sumN f n

structure Meter where
  day : Nat
  had : Nat
  left : Nat
  sunk : Nat

/-- One module. `there = false`: no such module yet. -/
structure Mod where
  there : Bool
  bucket : Nat
  waiting : Nat
  meter : Meter
  exits : Nat → Prop                   -- kinds of transactions by which money inside can be asked back

structure Books (Note : Type) where
  time : Nat
  epoch : Nat
  issued : Nat
  minted : Nat
  burned : Nat
  notes : Nat
  bonds : Nat                          -- bonds and stakes together
  fees : Nat
  insurance : Nat
  mods : Nat → Mod                     -- by number, below `slots`
  has : Note → Prop                    -- the notes there are
  amt : Nat → Nat                      -- each validator's bond with its releases, and each stake; by number, below `holds`
  known : Nat → Prop                   -- validators whose key is known

/-- Everything arbitrary. -/
structure World where
  Note : Type
  slots : Nat
  holds : Nat
  own : Nat → Nat                      -- who holds the rights to a bond or stake, recoveries followed; fixed while we look
  proof : Nat → Prop                   -- two genuine votes of this validator against each other exist
  dayMs : Nat
  epochMs : Nat
  yearMs : Nat                         -- 365 days
  floor : Nat                          -- 1,000 BHRAM a day can always leave a module

variable {W : World}

def tot (W : World) (f : Nat → Nat) : Nat := sumN f W.holds
/-- What belongs to owner `o`. -/
def ofOwner (W : World) (o : Nat) (f : Nat → Nat) : Nat := sumN (fun h => if W.own h = o then f h else 0) W.holds

def Mod.size (m : Mod) : Nat := if m.there = true then m.bucket else 0
def buckets (W : World) (f : Nat → Mod) : Nat := sumN (fun i => (f i).size) W.slots

def Books.sum (W : World) (b : Books W.Note) : Nat :=
  b.notes + b.bonds + b.fees + b.insurance + b.burned + buckets W b.mods

/-- What may leave in a day. -/
def allowance (W : World) (had : Nat) : Nat := max (had * 1000 / 10000) W.floor

/-- The meter with which a module goes into the block: the running one, or a new one for a new day or a new module. -/
def Mod.start (W : World) (m : Mod) (time : Nat) : Meter :=
  if m.there = true ∧ time / W.dayMs = m.meter.day then m.meter else ⟨time / W.dayMs, m.size, 0, 0⟩

/-- New on the meters in this block, over all modules. -/
def cameIn (W : World) (t : Nat) (b a : Nat → Mod) : Nat := sumN (fun i => if (a i).there = true then (a i).meter.had - ((b i).start W t).had else 0) W.slots
def leftNow (W : World) (t : Nat) (b a : Nat → Mod) : Nat := sumN (fun i => if (a i).there = true then (a i).meter.left - ((b i).start W t).left else 0) W.slots
def sunkNow (W : World) (t : Nat) (b a : Nat → Mod) : Nat := sumN (fun i => if (a i).there = true then (a i).meter.sunk - ((b i).start W t).sunk else 0) W.slots

/-- Greatest emission at the end of an epoch. -/
def most (W : World) (b : Books W.Note) : Nat := (CAP - b.issued) * 369 * W.epochMs / (10000 * W.yearMs) + 1

/-- What the block did, as the kernel reads it from the transactions, and the rules' own account of it (`Flows`). -/
structure Block (W : World) where
  spends : W.Note → Prop               -- spent by a transaction that the note's lock, its owner or his heir allows (law 2)
  put : Nat → Nat                      -- from notes into this bond or stake
  back : Nat → Nat                     -- released from it and paid to its owner
  fresh : Nat → Prop                   -- validators whose key came with a transaction of this block
  feesIn : Nat                         -- fees of the block's transactions
  depIn : Nat                          -- what module transactions gave more than they took (notes, fee)
  relOut : Nat                         -- what they took more than they gave; of those to be paid later, the fee
  made : Nat                           -- notes made outside transactions: pay, rewards, payments of modules. The ledger names them
  feesBurned : Nat
  feesInsured : Nat
  modBurned : Nat
  modInsured : Nat
  rewards : Nat
  toModules : Nat
  lost : Nat → Nat                     -- burned of this validator for cheating
  claims : Nat

/-- The fees that are shared out in this block. -/
def closing (b a : Books W.Note) : Nat := if a.epoch = b.epoch then 0 else b.fees
/-- New coins and the paid part of the fees. -/
def earned (b : Books W.Note) (x : Block W) (a : Books W.Note) : Nat := (a.minted - b.minted) + (closing b a - (x.feesInsured + x.feesBurned))

/-- `follows`, `sums`, `flows`, and the totals of `locked_up` and `crossed`. -/
structure Totals (W : World) (b : Books W.Note) (x : Block W) (a : Books W.Note) : Prop where
  time : b.time < a.time
  epoch : a.epoch = b.epoch ∨ a.epoch = b.epoch + 1
  cap : a.issued ≤ CAP
  whole : a.sum W = a.issued
  minted : b.minted ≤ a.minted
  emission : a.minted ≤ b.minted + if a.epoch = b.epoch then 0 else most W b
  issued : a.issued + b.minted = b.issued + a.minted
  notes : a.notes + x.depIn + x.feesIn + tot W x.put = b.notes + x.made + tot W x.back + x.relOut
  share1 : x.feesInsured = closing b a / 10
  share2 : x.feesInsured + x.feesBurned ≤ closing b a
  share3 : closing b a - (x.feesInsured + x.feesBurned) ≤ closing b a * 4 / 10
  fees : a.fees + closing b a = b.fees + x.feesIn
  burned : a.burned = b.burned + x.feesBurned + x.modBurned + tot W x.lost
  pool : a.insurance + x.rewards + x.toModules = b.insurance + x.feesInsured + x.modInsured
  claimed : x.rewards * 4 ≤ (b.insurance + x.feesInsured + x.modInsured) * x.claims
  sunk : sunkNow W a.time b.mods a.mods = x.modBurned + x.modInsured
  listed : b.bonds + tot W a.amt = a.bonds + tot W b.amt
  /-- `grown`: earned into bonds. `other`: payments the modules made themselves. `over`: from one module to another. -/
  crossed : ∃ grown other over, a.bonds + tot W x.back + tot W x.lost = b.bonds + tot W x.put + grown ∧ grown ≤ earned b x a ∧
    x.made + grown = earned b x a + x.rewards + other ∧
    cameIn W a.time b.mods a.mods = x.toModules + x.depIn + over ∧ leftNow W a.time b.mods a.mods = x.relOut + other + over

/-- What is checked of one module. -/
structure ModOk (W : World) (t : Nat) (b a : Mod) : Prop where
  waits : a.waiting ≤ a.bucket
  today : a.meter.day = t / W.dayMs
  rest : a.bucket + a.meter.left + a.meter.sunk = a.meter.had
  had : (b.start W t).had ≤ a.meter.had
  left : (b.start W t).left ≤ a.meter.left
  sunk : (b.start W t).sunk ≤ a.meter.sunk
  rate : a.meter.left ≤ allowance W a.meter.had
  exits : b.there = true → ∀ k, b.exits k → a.exits k

/-- `check_block`. -/
structure Lawful (W : World) (b : Books W.Note) (x : Block W) (a : Books W.Note) : Prop where
  totals : Totals W b x a
  gone : ∀ n, b.has n → ¬ a.has n → x.spends n
  kept : ∀ i, (b.mods i).there = true → (a.mods i).there = true
  mods : ∀ i, (a.mods i).there = true → ModOk W a.time (b.mods i) (a.mods i)
  owners : ∀ o, ofOwner W o b.amt + ofOwner W o x.put ≤ ofOwner W o a.amt + ofOwner W o x.back + ofOwner W o x.lost
  proved : ∀ h, 0 < x.lost h → (b.known h ∨ x.fresh h) ∧ W.proof h

/-- The books from which a chain starts: sums right, meters right. Every lawful block keeps it so. -/
structure Sound (W : World) (b : Books W.Note) : Prop where
  cap : b.issued ≤ CAP
  whole : b.sum W = b.issued
  rest : ∀ i, (b.mods i).there = true → (b.mods i).bucket + (b.mods i).meter.left + (b.mods i).meter.sunk = (b.mods i).meter.had

theorem Lawful.sound {b a : Books W.Note} {x} (y : Lawful W b x a) : Sound W a :=
  ⟨y.totals.cap, y.totals.whole, fun i h => (y.mods i h).rest⟩

/-- A chain of lawful blocks. -/
inductive Run (W : World) (b0 : Books W.Note) : List (Block W) → Books W.Note → Prop
  | start : Run W b0 [] b0
  | step {l b x a} : Run W b0 l b → Lawful W b x a → Run W b0 (x :: l) a

/-! ### Nothing from nothing, and the cap -/

/-- **Never above 369,000,000, and all places together are exactly what was issued,** whatever rules were voted. -/
theorem supply {b0 b : Books W.Note} {l} (h0 : Sound W b0) (h : Run W b0 l b) : b.issued ≤ CAP ∧ b.sum W = b.issued := by
  cases h with
  | start => exact ⟨h0.cap, h0.whole⟩
  | step _ y => exact ⟨y.totals.cap, y.totals.whole⟩

/-- **Only the emission issues.** -/
theorem nothing_from_nothing {b0 b : Books W.Note} {l} (h : Run W b0 l b) :
    b.issued + b0.minted = b0.issued + b.minted ∧ b0.minted ≤ b.minted := by
  induction h with
  | start => exact ⟨rfl, Nat.le_refl _⟩
  | step _ y ih => have := y.totals.issued; have := y.totals.minted; omega

/-- **Within an epoch nothing at all is issued.** -/
theorem none_within_an_epoch {b a : Books W.Note} {x} (y : Lawful W b x a) (e : a.epoch = b.epoch) : a.issued = b.issued := by
  have h1 := y.totals.emission; have h2 := y.totals.issued; have h3 := y.totals.minted
  rw [if_pos e] at h1; omega

/-- **No coin leaves its owner without his rule.** -/
theorem note_stays {b0 b : Books W.Note} {l} (h : Run W b0 l b) {n : W.Note} (h0 : b0.has n) (hs : ∀ x, x ∈ l → ¬ x.spends n) : b.has n := by
  induction h with
  | start => exact h0
  | step _ y ih =>
    have := ih fun x hx => hs x (List.mem_cons_of_mem _ hx)
    exact Classical.byContradiction fun g => hs _ (List.mem_cons_self) (y.gone n this g)

theorem sumN_zero {f : Nat → Nat} (h : ∀ i, f i = 0) : ∀ n, sumN f n = 0 := by
  intro n; induction n with
  | zero => rfl
  | succ n ih => simp only [sumN, h, ih]

/-- **An owner's bonds and stakes never shrink** while he withdraws nothing and there is no proof that one of his validators cheated.
So nobody's bond can be moved to somebody else. -/
theorem owner_keeps {b0 b : Books W.Note} {l} (h : Run W b0 l b) {o : Nat} (hp : ∀ i, W.own i = o → ¬ W.proof i)
    (hw : ∀ x, x ∈ l → ∀ i, W.own i = o → x.back i = 0) : ofOwner W o b0.amt ≤ ofOwner W o b.amt := by
  induction h with
  | start => exact Nat.le_refl _
  | @step l b x a _ y ih =>
    have ih := ih fun x hx => hw x (List.mem_cons_of_mem _ hx)
    have h1 : ofOwner W o x.back = 0 := sumN_zero (fun i => by
      by_cases e : W.own i = o
      · rw [if_pos e]; exact hw x List.mem_cons_self i e
      · rw [if_neg e]) _
    have h2 : ofOwner W o x.lost = 0 := sumN_zero (fun i => by
      by_cases e : W.own i = o
      · rw [if_pos e]
        exact Nat.eq_zero_of_not_pos fun g => hp i e (y.proved i g).2
      · rw [if_neg e]) _
    have := y.owners o; omega

/-- **A module is never thrown out.** -/
theorem module_stays {b0 b : Books W.Note} {l} (h : Run W b0 l b) {i} (h0 : (b0.mods i).there = true) : (b.mods i).there = true := by
  induction h with
  | start => exact h0
  | step _ y ih => exact y.kept i ih

/-- **No exit is ever taken away.** -/
theorem exit_stays {b0 b : Books W.Note} {l} (h : Run W b0 l b) {i k} (h0 : (b0.mods i).there = true) (h1 : (b0.mods i).exits k) :
    (b.mods i).exits k := by
  induction h with
  | start => exact h1
  | step r y ih => exact (y.mods i (y.kept i (module_stays r h0))).exits (module_stays r h0) k ih

/-! ### Every coin has one cause -/

theorem start_rest {b : Books W.Note} (s : Sound W b) (i t : Nat) :
    ((b.mods i).start W t).had = (b.mods i).size + ((b.mods i).start W t).left + ((b.mods i).start W t).sunk := by
  unfold Mod.start Mod.size
  by_cases h : (b.mods i).there = true
  · have := s.rest i h
    by_cases d : t / W.dayMs = (b.mods i).meter.day
    · rw [if_pos ⟨h, d⟩, if_pos h]; exact this.symm
    · rw [if_neg (fun e => d e.2), if_pos h]; rfl
  · rw [if_neg (fun e => h e.1), if_neg h]; rfl

/-- What the buckets hold is what they held, and what came in less what left and what was burned or insured. -/
theorem buckets_move {b a : Books W.Note} {x} (s : Sound W b) (y : Lawful W b x a) :
    buckets W a.mods + leftNow W a.time b.mods a.mods + sunkNow W a.time b.mods a.mods = buckets W b.mods + cameIn W a.time b.mods a.mods := by
  unfold buckets leftNow sunkNow cameIn
  have : ∀ n, sumN (fun i => (a.mods i).size) n +
      sumN (fun i => if (a.mods i).there = true then (a.mods i).meter.left - ((b.mods i).start W a.time).left else 0) n +
      sumN (fun i => if (a.mods i).there = true then (a.mods i).meter.sunk - ((b.mods i).start W a.time).sunk else 0) n =
      sumN (fun i => (b.mods i).size) n +
      sumN (fun i => if (a.mods i).there = true then (a.mods i).meter.had - ((b.mods i).start W a.time).had else 0) n := by
    intro n
    induction n with
    | zero => rfl
    | succ n ih =>
      simp only [sumN]
      have r := start_rest s n a.time
      by_cases h : (a.mods n).there = true
      · have m := y.mods n h
        have := m.rest; have := m.had; have := m.left; have := m.sunk
        simp only [h, if_true]
        have e : (a.mods n).size = (a.mods n).bucket := if_pos h
        omega
      · have hb : ¬ (b.mods n).there = true := fun g => h (y.kept n g)
        have e1 : (a.mods n).size = 0 := if_neg h
        have e2 : (b.mods n).size = 0 := if_neg hb
        rw [if_neg h, if_neg h, if_neg h]; omega
  exact this W.slots

/-- **What goes into a module arrives, and what leaves it is on the meter:** `paid` are the payments that modules made themselves. -/
theorem buckets_bound {b a : Books W.Note} {x} (s : Sound W b) (y : Lawful W b x a) : ∃ paid, paid ≤ leftNow W a.time b.mods a.mods ∧
    buckets W a.mods + x.modBurned + x.modInsured + x.relOut + paid = buckets W b.mods + x.depIn + x.toModules := by
  obtain ⟨g, p, v, _, _, _, h4, h5⟩ := y.totals.crossed
  have := buckets_move s y
  have := y.totals.sunk
  exact ⟨p, by omega, by omega⟩

/-- **Every coin made outside transactions has a source:** new coins, the paid part of the fees, rewards, and payments of modules that are on their meters. -/
theorem every_coin_has_a_source {b a : Books W.Note} {x} (y : Lawful W b x a) :
    x.made + (a.bonds + tot W x.back + tot W x.lost) ≤ b.bonds + tot W x.put + earned b x a + x.rewards + leftNow W a.time b.mods a.mods := by
  obtain ⟨g, p, v, h1, h2, h3, h4, h5⟩ := y.totals.crossed
  omega

/-- The two thefts that 92e0e58 let pass are refused: when nothing left a module, nothing was earned and nobody rewarded, no note was made. -/
theorem no_free_note {b a : Books W.Note} {x} (y : Lawful W b x a) (h1 : leftNow W a.time b.mods a.mods = 0) (h2 : earned b x a = 0)
    (h3 : x.rewards = 0) : x.made = 0 := by
  obtain ⟨g, p, v, _, _, _, _, _⟩ := y.totals.crossed
  omega

/-! ### Exits: how much can leave a module in a day -/

theorem later {b0 b : Books W.Note} {l} (h : Run W b0 l b) : b0.time ≤ b.time := by
  induction h with
  | start => exact Nat.le_refl _
  | step _ y ih => have := y.totals.time; omega

theorem had_grows {b0 b : Books W.Note} {l} (h : Run W b0 l b) {i} (h0 : (b0.mods i).there = true)
    (d0 : (b0.mods i).meter.day = b0.time / W.dayMs) (d : b.time / W.dayMs = b0.time / W.dayMs) :
    (b0.mods i).meter.had ≤ (b.mods i).meter.had := by
  induction h with
  | start => exact Nat.le_refl _
  | @step l b x a r y ih =>
    have t1 : b0.time / W.dayMs ≤ b.time / W.dayMs := Nat.div_le_div_right (later r)
    have t2 : b.time / W.dayMs ≤ a.time / W.dayMs := Nat.div_le_div_right (Nat.le_of_lt y.totals.time)
    have hb := module_stays r h0
    have db : (b.mods i).meter.day = b.time / W.dayMs := by
      cases r with
      | start => exact d0
      | step _ z => exact (z.mods i hb).today
    have := (y.mods i (y.kept i hb)).had
    unfold Mod.start at this
    rw [if_pos ⟨hb, by omega⟩] at this
    exact Nat.le_trans (ih (by omega)) this

/-- **In one day a module loses at most a tenth of what it had that morning (or the floor), plus what was burned or insured.**
`b0` is the last block of an earlier day, `b1` the first of the day, `b` any later one of the same day. -/
theorem day_rate {b0 b1 b : Books W.Note} {x l} (y : Lawful W b0 x b1) (h : Run W b1 l b) {i} (h0 : (b0.mods i).there = true)
    (new : (b0.mods i).meter.day ≠ b1.time / W.dayMs) (d : b.time / W.dayMs = b1.time / W.dayMs) :
    (b0.mods i).bucket ≤ (b.mods i).bucket + allowance W (b0.mods i).bucket + (b.mods i).meter.sunk := by
  have h1 := y.kept i h0
  have hi := module_stays h h1
  have e1 := (y.mods i h1).had
  unfold Mod.start Mod.size at e1
  rw [if_neg (fun e => new e.2.symm), if_pos h0] at e1
  have hB := Nat.le_trans e1 (had_grows h h1 (y.mods i h1).today d)
  have m : (b.mods i).bucket + (b.mods i).meter.left + (b.mods i).meter.sunk = (b.mods i).meter.had ∧
      (b.mods i).meter.left ≤ allowance W (b.mods i).meter.had := by
    cases h with
    | start => exact ⟨(y.mods i hi).rest, (y.mods i hi).rate⟩
    | step _ z => exact ⟨(z.mods i hi).rest, (z.mods i hi).rate⟩
  obtain ⟨r, q⟩ := m
  unfold allowance at q ⊢
  dsimp only at hB
  rcases Nat.le_total ((b.mods i).meter.had * 1000 / 10000) W.floor with c | c
  · rw [Nat.max_eq_right c] at q
    have := Nat.le_max_right ((b0.mods i).bucket * 1000 / 10000) W.floor
    omega
  · rw [Nat.max_eq_left c] at q
    have := Nat.le_max_left ((b0.mods i).bucket * 1000 / 10000) W.floor
    omega

end Vote.Law
