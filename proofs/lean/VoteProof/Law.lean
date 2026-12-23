/-! The money laws of the law kernel, as `bhram_law::check_block` checks them (docs/LAW-KERNEL.md and
crates/bhram-law/src/money.rs on branch `lawkernel`, f498472). A main network, not a zone. All numbers are whole micro.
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

def Books.sum (W : World) (b : Books W.Note) : Nat :=
  b.notes + b.bonded + b.staked + b.fees + b.insurance + b.burned + buckets b.mods W.slots

/-- What may leave in a day. -/
def allowance (W : World) (had : Nat) : Nat := max (had * 1000 / 10000) W.floor

/-- The meter of the running day. -/
def Meter.at_ (W : World) (m : Meter) (time bucket : Nat) : Meter :=
  if time / W.dayMs = m.day then m else ⟨time / W.dayMs, bucket, 0, 0⟩

/-- Greatest emission at the end of an epoch. -/
def most (W : World) (b : Books W.Note) : Nat := (CAP - b.issued) * 369 * W.epochMs / (10000 * W.yearMs) + 1

/-- What the block did, as the kernel reads it from the transactions. -/
structure Block (W : World) where
  spends : W.Note → Prop               -- spent by a transaction that the note's lock, its owner or his heir allows (law 2)
  put : Nat                            -- from notes into bonds and stakes
  withdrawn : Nat                      -- released bonds and stakes, paid to their owners

/-- `check_block`, line by line. -/
structure Lawful (W : World) (b : Books W.Note) (x : Block W) (a : Books W.Note) : Prop where
  time : b.time < a.time
  epoch : a.epoch = b.epoch ∨ a.epoch = b.epoch + 1
  cap : a.issued ≤ CAP
  whole : a.sum W = a.issued
  burned : b.burned ≤ a.burned
  minted : b.minted ≤ a.minted
  emission : a.minted ≤ b.minted + if a.epoch = b.epoch then 0 else most W b
  issued : a.issued + b.minted = b.issued + a.minted
  gone : ∀ n, b.has n → ¬ a.has n → x.spends n
  locked1 : b.bonded + b.staked + x.put ≤ a.bonded + a.staked + x.withdrawn + (a.burned - b.burned)
  locked2 : a.bonded + a.staked + x.withdrawn ≤ b.bonded + b.staked + x.put + (a.minted - b.minted) + if a.epoch = b.epoch then 0 else b.fees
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

/-! ### Two gaps in `check_block`, each shown by a block that it lets pass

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

def nothing : Mod := ⟨false, 0, 0, ⟨0, 0, 0, 0⟩⟩

def a0 : Books Unit := ⟨1, 0, 5000000000000, 0, 0, 0, 0, 0, 0, 0, fun i => if i = 0 then ⟨true, 5000000000000, 0, ⟨0, 5000000000000, 0, 0⟩⟩ else nothing, fun _ => True⟩
def a1 : Books Unit := ⟨2, 0, 5000000000000, 0, 0, 5000000000000, 0, 0, 0, 0, fun i => if i = 0 then ⟨true, 0, 0, ⟨0, 5000000000000, 0, 5000000000000⟩⟩ else nothing, fun _ => True⟩

/-- **Gap 1: the day's rate can be passed by.** A module of 5,000,000 BHRAM is emptied into notes in one block. Its meter calls the
money "sunk" (burned or insured), and nothing compares that with what was really burned or insured: here both stay at 0. -/
theorem sunk_is_not_checked : ∃ x : Block W1, Lawful W1 a0 x a1 ∧ (a0.mods 0).bucket = 5000000000000 ∧ (a1.mods 0).bucket = 0 ∧
    a1.notes = a0.notes + 5000000000000 ∧ a1.burned = a0.burned ∧ a1.insurance = a0.insurance := by
  refine ⟨⟨fun _ => False, 0, 0⟩, ?_, rfl, rfl, rfl, rfl, rfl⟩
  have m : ∀ i, (a1.mods i).there = true → i = 0 := by
    intro i h; by_cases e : i = 0
    · exact e
    · simp [a1, e, nothing] at h
  constructor
  case kept => intro i h; by_cases e : i = 0 <;> simp_all [a0, a1, nothing]
  case waits | today | rest | runs | rate => intro i h; have := m i h; subst this; decide
  case gone => intro n _ h; exact absurd trivial h
  all_goals decide

def c0 : Books Unit := ⟨1, 0, 1100, 0, 0, 100, 1000, 0, 0, 0, fun _ => nothing, fun _ => True⟩
def c1 : Books Unit := ⟨2, 0, 1100, 0, 5, 95, 995, 0, 5, 0, fun _ => nothing, fun _ => True⟩

/-- **Gap 2: bonds can pay for burned fees.** A fee of 10 is paid, half of it is burned. The bonds shrink by 5 although no owner
withdrew and nobody was punished, and 5 turn up in notes: the same burned coins are taken as the reason twice. -/
theorem burned_counts_twice : ∃ x : Block W1, x.withdrawn = 0 ∧ x.put = 0 ∧ Lawful W1 c0 x c1 ∧
    c1.bonded + 5 = c0.bonded ∧ c1.burned + c1.fees = c0.burned + 10 ∧ c1.notes + 5 = c0.notes := by
  refine ⟨⟨fun _ => False, 0, 0⟩, rfl, rfl, ?_, rfl, rfl, rfl⟩
  constructor
  case kept | waits | today | rest | runs | rate => intro i h; simp [c0, c1, nothing] at h
  case gone => intro n _ h; exact absurd trivial h
  all_goals decide

end Vote.Law
