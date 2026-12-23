/-! The money laws of the law kernel, as `bhram_law::check_block` checks them (docs/LAW-KERNEL.md and
crates/bhram-law/src/money.rs on branch `lawkernel`, 92e0e58). A main network, not a zone. All numbers are whole micro.
The rules in force may do ANYTHING; a block stands only if it is `Lawful`. What follows from that alone? -/

namespace Vote.Law

/-- Whatever the program's 128-bit sums can hold; overflow is not modelled. -/
def CAP : Nat := 369000000 * 1000000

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
  bonded : Nat
  staked : Nat
  fees : Nat
  insurance : Nat
  mods : Nat → Mod                     -- by number, below `slots`
  has : Note → Prop                    -- the notes there are

/-- Everything arbitrary. -/
structure World where
  Note : Type
  slots : Nat
  dayMs : Nat
  dayPos : 0 < dayMs
  epochMs : Nat
  yearMs : Nat                         -- 365 days
  yearPos : 0 < yearMs
  floor : Nat                          -- 1,000 BHRAM a day can always leave a module

variable {W : World}

def buckets (f : Nat → Mod) : Nat → Nat
  | 0 => 0
  | n + 1 => (f n).bucket + buckets f n

/-- What may leave in a day. -/
def allowance (W : World) (had : Nat) : Nat := max (had * 1000 / 10000) W.floor

/-- The meter of the running day. -/
def Meter.at_ (W : World) (m : Meter) (time bucket : Nat) : Meter :=
  if time / W.dayMs = m.day then m else ⟨time / W.dayMs, bucket, 0, 0⟩

/-- New "sunk" (burned or insured) over all modules. -/
def sunkNew (W : World) (time : Nat) (b a : Nat → Mod) : Nat → Nat
  | 0 => 0
  | n + 1 => (if (a n).there = true then (a n).meter.sunk - (Meter.at_ W (b n).meter time (b n).bucket).sunk else 0) + sunkNew W time b a n

def Books.sum (W : World) (b : Books W.Note) : Nat :=
  b.notes + b.bonded + b.staked + b.fees + b.insurance + b.burned + buckets b.mods W.slots

/-- Greatest emission at the end of an epoch. -/
def most (W : World) (b : Books W.Note) : Nat := (CAP - b.issued) * 369 * W.epochMs / (10000 * W.yearMs) + 1

/-- What the block did, as the kernel reads it from the transactions, and the rules' own account of it (`Flows`). -/
structure Block (W : World) where
  spends : W.Note → Prop               -- spent by a transaction that the note's lock, its owner or his heir allows (law 2)
  put : Nat                            -- from notes into bonds and stakes
  withdrawn : Nat                      -- released bonds and stakes, paid to their owners
  feesIn : Nat                         -- fees of the block's transactions
  modIn : Nat                          -- notes that module transactions took
  modOut : Nat                         -- what they gave in notes, fees and bonds (without those to be paid later)
  made : Nat                           -- notes made outside transactions: pay, rewards, later payments. The ledger names them
  laterPaid : Nat                      -- of these: payments of modules that had waited
  feesBurned : Nat
  feesInsured : Nat
  modBurned : Nat
  modInsured : Nat
  rewards : Nat
  toModules : Nat
  punished : Nat
  claims : Nat

/-- The fees that are shared out in this block. -/
def closing (b a : Books W.Note) : Nat := if a.epoch = b.epoch then 0 else b.fees

/-- `check_block`, line by line. -/
structure Lawful (W : World) (b : Books W.Note) (x : Block W) (a : Books W.Note) : Prop where
  time : b.time < a.time
  epoch : a.epoch = b.epoch ∨ a.epoch = b.epoch + 1
  cap : a.issued ≤ CAP
  whole : a.sum W = a.issued
  minted : b.minted ≤ a.minted
  emission : a.minted ≤ b.minted + if a.epoch = b.epoch then 0 else most W b
  issued : a.issued + b.minted = b.issued + a.minted
  gone : ∀ n, b.has n → ¬ a.has n → x.spends n
  notes : a.notes + x.modIn + x.feesIn + x.put = b.notes + x.made + x.withdrawn + x.modOut
  share1 : x.feesInsured = closing b a / 10
  share2 : x.feesInsured + x.feesBurned ≤ closing b a
  share3 : closing b a - (x.feesInsured + x.feesBurned) ≤ closing b a * 4 / 10
  fees : a.fees + closing b a = b.fees + x.feesIn
  burned : a.burned = b.burned + x.feesBurned + x.modBurned + x.punished
  pool : a.insurance + x.rewards + x.toModules = b.insurance + x.feesInsured + x.modInsured
  claimed : x.rewards * 4 ≤ (b.insurance + x.feesInsured + x.modInsured) * x.claims
  sunk : sunkNew W a.time b.mods a.mods W.slots = x.modBurned + x.modInsured
  locked1 : b.bonded + b.staked + x.put ≤ a.bonded + a.staked + x.withdrawn + x.punished
  locked2 : a.bonded + a.staked + x.withdrawn + x.punished ≤
    b.bonded + b.staked + x.put + (a.minted - b.minted) + (closing b a - (x.feesInsured + x.feesBurned))
  exits : ∀ i, (a.mods i).there = true → ∀ k, (b.mods i).exits k → (a.mods i).exits k
  kept : ∀ i, (b.mods i).there = true → (a.mods i).there = true
  waits : ∀ i, (a.mods i).there = true → (a.mods i).waiting ≤ (a.mods i).bucket
  today : ∀ i, (a.mods i).there = true → (a.mods i).meter.day = a.time / W.dayMs
  rest : ∀ i, (a.mods i).there = true → (a.mods i).bucket + (a.mods i).meter.left + (a.mods i).meter.sunk = (a.mods i).meter.had
  runs : ∀ i, (a.mods i).there = true →
    ((b.mods i).meter.at_ W a.time (b.mods i).bucket).had ≤ (a.mods i).meter.had ∧
    ((b.mods i).meter.at_ W a.time (b.mods i).bucket).left ≤ (a.mods i).meter.left ∧
    ((b.mods i).meter.at_ W a.time (b.mods i).bucket).sunk ≤ (a.mods i).meter.sunk
  rate : ∀ i, (a.mods i).there = true → (a.mods i).meter.left ≤ allowance W (a.mods i).meter.had

/-- A chain of lawful blocks. -/
inductive Run (W : World) (b0 : Books W.Note) : List (Block W) → Books W.Note → Prop
  | start : Run W b0 [] b0
  | step {l b x a} : Run W b0 l b → Lawful W b x a → Run W b0 (x :: l) a

/-! ### Nothing from nothing, and the cap -/

/-- **Never above 369,000,000, and all places together are exactly what was issued,** whatever rules were voted. -/
theorem supply {b0 b : Books W.Note} {l} (h0 : b0.issued ≤ CAP ∧ b0.sum W = b0.issued) (h : Run W b0 l b) :
    b.issued ≤ CAP ∧ b.sum W = b.issued := by
  cases h with
  | start => exact h0
  | step _ y => exact ⟨y.cap, y.whole⟩

/-- **Only the emission issues:** coins that anybody can hold (all but the burned ones) grow by the newly minted ones at most. -/
theorem nothing_from_nothing {b0 b : Books W.Note} {l} (h : Run W b0 l b) :
    b.issued + b0.minted = b0.issued + b.minted ∧ b0.minted ≤ b.minted := by
  induction h with
  | start => exact ⟨rfl, Nat.le_refl _⟩
  | step _ y ih => have := y.issued; have := y.minted; omega

/-- **Within an epoch nothing at all is issued.** -/
theorem none_within_an_epoch {b a : Books W.Note} {x} (y : Lawful W b x a) (e : a.epoch = b.epoch) : a.issued = b.issued := by
  have h1 := y.emission; have h2 := y.issued; have h3 := y.minted
  rw [if_pos e] at h1; omega

/-- **No coin leaves its owner without his rule:** a note that no allowed transaction spends is still there after any number of blocks. -/
theorem note_stays {b0 b : Books W.Note} {l} (h : Run W b0 l b) {n : W.Note} (h0 : b0.has n) (hs : ∀ x, x ∈ l → ¬ x.spends n) : b.has n := by
  induction h with
  | start => exact h0
  | step _ y ih =>
    have := ih fun x hx => hs x (List.mem_cons_of_mem _ hx)
    exact Classical.byContradiction fun g => hs _ (List.mem_cons_self) (y.gone n this g)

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
  | step r y ih => exact y.exits i (y.kept i (module_stays r h0)) k ih

/-! ### Every coin has one cause -/

/-- **Bonds and stakes shrink only by what was withdrawn and what was burned for cheating,** and what was burned for cheating is
not what was burned of fees or by modules. -/
theorem bonds_have_a_cause {b a : Books W.Note} {x} (y : Lawful W b x a) :
    b.bonded + b.staked + x.put + (b.burned + x.feesBurned + x.modBurned) ≤ a.bonded + a.staked + x.withdrawn + a.burned := by
  have := y.locked1; have := y.burned; omega

theorem sunk_part {W : World} {time} {b a : Nat → Mod} {i} (h : (a i).there = true) : ∀ n, i < n →
    (a i).meter.sunk - (Meter.at_ W (b i).meter time (b i).bucket).sunk ≤ sunkNew W time b a n := by
  intro n
  induction n with
  | zero => intro h; omega
  | succ n ih =>
    intro l
    simp only [sunkNew]
    by_cases e : i = n
    · subst e; rw [if_pos h]; exact Nat.le_add_right _ _
    · exact Nat.le_trans (ih (by omega)) (Nat.le_add_left _ _)

/-- What one module calls "sunk" in a block is at most what the block names as burned or insured by modules. -/
theorem sunk_is_named {b a : Books W.Note} {x} (y : Lawful W b x a) {i} (h : (a.mods i).there = true) (hi : i < W.slots) :
    (a.mods i).meter.sunk ≤ (Meter.at_ W (b.mods i).meter a.time (b.mods i).bucket).sunk + x.modBurned + x.modInsured := by
  have := sunk_part (W := W) (time := a.time) (b := b.mods) h W.slots hi
  have := y.sunk; omega

/-- The line that is still missing in `check_block`: what the buckets gained and lost is what module transactions brought and took,
what came from the insurance pool, and what was paid after waiting. -/
def BucketsBound (b : Books W.Note) (x : Block W) (a : Books W.Note) : Prop :=
  buckets a.mods W.slots + x.modBurned + x.modInsured + x.modOut + x.laterPaid = buckets b.mods W.slots + x.modIn + x.toModules

/-- **With that line every coin made outside transactions has a source:** what was made in notes and what bonds gained is exactly
the new coins, the paid part of the fees, rewards, and modules' payments that had waited. -/
theorem every_coin_has_a_source {b a : Books W.Note} {x} (y : Lawful W b x a) (hb : b.sum W = b.issued) (z : BucketsBound b x a) :
    x.made + (a.bonded + a.staked + x.withdrawn + x.punished) + b.minted + (x.feesInsured + x.feesBurned) =
      (b.bonded + b.staked + x.put) + a.minted + closing b a + x.rewards + x.laterPaid := by
  have h1 := y.whole; have h2 := y.issued; have h3 := y.notes; have h4 := y.fees; have h5 := y.burned; have h6 := y.pool
  unfold Books.sum at h1 hb
  unfold BucketsBound at z
  omega

/-! ### Exits: how much can leave a module in a day -/

/-- While one day lasts, the meter only goes forward. -/
theorem same_day {b a : Books W.Note} {x} (y : Lawful W b x a) {i} (hb : (b.mods i).there = true)
    (d : (b.mods i).meter.day = a.time / W.dayMs) :
    (b.mods i).meter.had ≤ (a.mods i).meter.had ∧ (b.mods i).meter.sunk ≤ (a.mods i).meter.sunk := by
  have := y.runs i (y.kept i hb)
  simp only [Meter.at_, d, if_true] at this
  exact ⟨this.1, this.2.2⟩

theorem later {b0 b : Books W.Note} {l} (h : Run W b0 l b) : b0.time ≤ b.time := by
  induction h with
  | start => exact Nat.le_refl _
  | step _ y ih => have := y.time; omega

theorem had_grows {b0 b : Books W.Note} {l} (h : Run W b0 l b) {i} (h0 : (b0.mods i).there = true)
    (d0 : (b0.mods i).meter.day = b0.time / W.dayMs) (d : b.time / W.dayMs = b0.time / W.dayMs) :
    (b0.mods i).meter.had ≤ (b.mods i).meter.had := by
  induction h with
  | start => exact Nat.le_refl _
  | @step l b x a r y ih =>
    have t1 : b0.time / W.dayMs ≤ b.time / W.dayMs := Nat.div_le_div_right (later r)
    have t2 : b.time / W.dayMs ≤ a.time / W.dayMs := Nat.div_le_div_right (Nat.le_of_lt y.time)
    have hb := module_stays r h0
    have db : (b.mods i).meter.day = b.time / W.dayMs := by
      cases r with
      | start => exact d0
      | step _ z => exact z.today i hb
    exact Nat.le_trans (ih (by omega)) (same_day y hb (by omega)).1

/-- **In one day a module loses at most a tenth of what it had that morning (or the floor), plus what its meter calls "sunk".**
`b0` is the last block of an earlier day, `b1` the first of the day, `b` any later one of the same day. Money that came in
and left again on that day does not help a thief. -/
theorem day_rate {b0 b1 b : Books W.Note} {x l} (y : Lawful W b0 x b1) (h : Run W b1 l b) {i} (h0 : (b0.mods i).there = true)
    (new : (b0.mods i).meter.day ≠ b1.time / W.dayMs) (d : b.time / W.dayMs = b1.time / W.dayMs) :
    (b0.mods i).bucket ≤ (b.mods i).bucket + allowance W (b0.mods i).bucket + (b.mods i).meter.sunk := by
  have h1 := y.kept i h0
  have hi := module_stays h h1
  have e1 := (y.runs i h1).1
  simp only [Meter.at_, if_neg (Ne.symm new)] at e1
  have e2 := had_grows h h1 (y.today i h1) d
  have hB := Nat.le_trans e1 e2
  have r : (b.mods i).bucket + (b.mods i).meter.left + (b.mods i).meter.sunk = (b.mods i).meter.had := by
    cases h with
    | start => exact y.rest i hi
    | step _ z => exact z.rest i hi
  have q : (b.mods i).meter.left ≤ allowance W (b.mods i).meter.had := by
    cases h with
    | start => exact y.rate i hi
    | step _ z => exact z.rate i hi
  unfold allowance at q ⊢
  rcases Nat.le_total ((b.mods i).meter.had * 1000 / 10000) W.floor with c | c
  · rw [Nat.max_eq_right c] at q
    have := Nat.le_max_right ((b0.mods i).bucket * 1000 / 10000) W.floor
    omega
  · rw [Nat.max_eq_left c] at q
    have := Nat.le_max_left ((b0.mods i).bucket * 1000 / 10000) W.floor
    omega

/-! ### Two gaps in `check_block` as it stands, each shown by a block that it lets pass

They need a fault in the ledger's own core or in a rule that reaches it; the kernel is there for exactly that case. -/

abbrev W1 : World where
  Note := Unit
  slots := 1
  dayMs := 86400000
  dayPos := by decide
  epochMs := 600000
  yearMs := 31536000000
  yearPos := by decide
  floor := 1000000000

def nothing : Mod := ⟨false, 0, 0, ⟨0, 0, 0, 0⟩, fun _ => False⟩
def one (bucket had sunk : Nat) (i : Nat) : Mod := if i = 0 then ⟨true, bucket, 0, ⟨0, had, 0, sunk⟩, fun _ => True⟩ else nothing

/-- An empty account of flows. -/
def quiet : Block W1 := ⟨fun _ => False, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0⟩

theorem one_there {b h s i} (t : (one b h s i).there = true) : i = 0 := by
  by_cases e : i = 0
  · exact e
  · simp [one, e, nothing] at t

def a0 : Books Unit := ⟨1, 0, 5000000000000, 0, 0, 0, 0, 0, 0, 0, one 5000000000000 5000000000000 0, fun _ => True⟩
def a1 : Books Unit := ⟨2, 0, 5000000000000, 0, 0, 5000000000000, 0, 0, 0, 0, one 0 5000000000000 5000000000000, fun _ => True⟩

/-- **Gap 1: the old theft still passes under two new names.** A module of 5,000,000 BHRAM is emptied into somebody's notes in one block.
The rules say: "all of it went into the insurance pool" and "the pool gave as much to modules". The pool is as empty as before,
no module got anything: nothing checks that `toModules` arrives in a bucket. -/
theorem to_modules_is_not_checked : ∃ x : Block W1, Lawful W1 a0 x a1 ∧ (a0.mods 0).bucket = 5000000000000 ∧ (a1.mods 0).bucket = 0 ∧
    a1.notes = a0.notes + 5000000000000 ∧ a1.burned = a0.burned ∧ a1.insurance = a0.insurance ∧ x.modOut = 0 := by
  refine ⟨{ quiet with made := 5000000000000, modInsured := 5000000000000, toModules := 5000000000000 }, ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  constructor
  case kept => intro i h; have := one_there h; subst this; rfl
  case exits => intro i h k _; have := one_there h; subst this; trivial
  case waits | today | rest | runs | rate => intro i h; have := one_there h; subst this; decide
  case gone => intro n _ h; exact absurd trivial h
  all_goals decide

def c0 : Books Unit := ⟨1, 0, 1100, 0, 0, 100, 1000, 0, 0, 0, one 0 0 0, fun _ => True⟩
def c1 : Books Unit := ⟨2, 0, 1100, 0, 0, 100, 1000, 0, 0, 0, one 0 0 0, fun _ => True⟩

/-- **Gap 2: what is paid into a module need not arrive.** Somebody pays 50 into a module. Its bucket stays as it was, and a note of 50
is made for somebody else. No meter sees it, so no daily rate holds it back. -/
theorem deposit_need_not_arrive : ∃ x : Block W1, Lawful W1 c0 x c1 ∧ x.modIn = 50 ∧ x.modOut = 0 ∧ (c1.mods 0).bucket = (c0.mods 0).bucket ∧ x.made = 50 := by
  refine ⟨{ quiet with modIn := 50, made := 50 }, ?_, rfl, rfl, rfl, rfl⟩
  constructor
  case kept => intro i h; have := one_there h; subst this; rfl
  case exits => intro i h k _; have := one_there h; subst this; trivial
  case waits | today | rest | runs | rate => intro i h; have := one_there h; subst this; decide
  case gone => intro n _ h; exact absurd trivial h
  all_goals decide

/-- Both blocks are refused once `BucketsBound` is checked: then no block makes a note when nothing was minted, no epoch ended, nobody was
rewarded, no bond changed and no module payment had waited. -/
theorem bound_refuses_both {b a : Books W.Note} {x} (y : Lawful W b x a) (hb : b.sum W = b.issued) (z : BucketsBound b x a)
    (e : a.epoch = b.epoch) (r : x.rewards = 0) (w : x.laterPaid = 0) (p : x.punished = 0)
    (q : a.bonded + a.staked + x.withdrawn = b.bonded + b.staked + x.put) : x.made = 0 := by
  have h := every_coin_has_a_source y hb z
  have i := none_within_an_epoch y e
  have j := y.issued
  have c : closing b a = 0 := if_pos e
  rw [c] at h; omega

end Vote.Law
