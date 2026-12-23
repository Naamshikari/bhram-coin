import VoteProof.Main
/-! The same machine as a program. It works on lists and answers yes or no, and prints the test vectors that the Rust crate
`bhram-vote` replays. `play_sound`: whatever this program does is a run of the proved model, so every theorem of `Main` holds for it. -/

namespace Vote.Exec
open Classical

structure Cfg where
  mem : List (Nat × Nat)               -- member, bond; the same list in every epoch
  bad : List Nat
  pays : List (Nat × List (Nat × Nat)) -- last epoch, notes with versions
  notes : Nat
  week : Nat
  weekRecords : Nat

def Cfg.spends (C : Cfg) (p : Nat) : List (Nat × Nat) := ((C.pays[p]?).map (·.2)).getD []
def Cfg.lastOf (C : Cfg) (p : Nat) : Nat := ((C.pays[p]?).map (·.1)).getD 0
def Cfg.usesB (C : Cfg) (p n : Nat) : Bool := (C.spends p).any (·.1 == n)
def Cfg.verOf (C : Cfg) (p n : Nat) : Nat := ((C.spends p).lookup n).getD 0

abbrev net (C : Cfg) : Net where
  Member := Nat
  Note := Nat
  Pay := Nat
  L := fun _ => C.mem
  bad := fun m => m ∈ C.bad
  uses := fun p n => C.usesB p n = true
  ver := C.verOf
  last := C.lastOf
  outs := fun _ _ => False
  born := fun _ => True
  sound := fun p => p < C.pays.length
  fit := fun _ _ => True
  bars := fun _ _ => False
  barsFit := fun _ _ h => h.elim
  c := 0
  D := 0
  S := 0
  W := C.week
  lag := 2

structure XRec where
  vers : List Nat
  held : List Nat
  spent : List Nat

structure XS where
  now : Nat
  votes : List (Nat × Nat × Nat × Nat)                 -- epoch, member, payment, time
  reports : List (Nat × Nat × List Nat × Nat × Nat)    -- epoch, member, payments, time, true time
  cur : Nat → Nat
  closed : Nat
  recs : Nat → XRec
  made : Nat → Nat
  clock : Nat → Nat

def begin_ : XS := ⟨0, [], [], fun _ => 1, 0, fun _ => ⟨[], [], []⟩, fun _ => 0, fun _ => 0⟩

variable {C : Cfg}

def absR (C : Cfg) (r : XRec) : Rec (net C) := ⟨fun n => r.vers.getD n 0, fun p => p ∈ r.held, fun p => p ∈ r.spent⟩

/-- The state of the proved model that a state of the program stands for. -/
def abs (C : Cfg) (x : XS) : State (net C) where
  now := x.now
  vote := fun e m p t => (e, m, p, t) ∈ x.votes
  report := fun e m c t r => ∃ ps : List Nat, (e, m, ps, t, r) ∈ x.reports ∧ c = fun p => p ∈ ps
  cur := x.cur
  closed := x.closed
  rcd := fun j => absR C (x.recs j)
  made := x.made
  clock := x.clock
  accepted := fun _ _ _ => False
  kept := fun _ _ _ => False

/-! ### Questions with yes or no -/

def weigh : List (Nat × Nat) → (Nat → Bool) → Nat
  | [], _ => 0
  | (m, w) :: l, f => (if f m then w else 0) + weigh l f

theorem weigh_eq (l : List (Nat × Nat)) (f : Nat → Bool) : weigh l f = wt l (fun m => f m = true) := by
  induction l with
  | nil => rfl
  | cons a l ih => obtain ⟨m, w⟩ := a; simp only [weigh, wt, ih]; by_cases h : f m = true <;> simp [h]

def quorumB (C : Cfg) (f : Nat → Bool) : Bool := decide (2 * weigh C.mem (fun _ => true) < 3 * weigh C.mem f)

theorem quorumB_iff {f : Nat → Bool} {e : Nat} : quorumB C f = true ↔ Quorum ((net C).L e) (fun m => f m = true) := by
  simp only [quorumB, decide_eq_true_eq, weigh_eq, Quorum, total]

def votedB (x : XS) (e m p : Nat) : Bool :=
  x.votes.any (fun v => v.1 == e && v.2.1 == m && v.2.2.1 == p) || x.reports.any (fun r => r.1 == e && r.2.1 == m && r.2.2.1.contains p)

theorem votedB_iff {x : XS} {e m p : Nat} : votedB x e m p = true ↔ Voted (abs C x) e m p := by
  simp only [votedB, Bool.or_eq_true, List.any_eq_true, Bool.and_eq_true, beq_iff_eq, List.contains_iff_mem, Voted, abs]
  constructor
  · rintro (⟨⟨a, b, c, d⟩, h, ⟨rfl, rfl⟩, rfl⟩ | ⟨⟨a, b, c, d, f⟩, h, ⟨rfl, rfl⟩, h'⟩)
    · exact Or.inl ⟨d, h⟩
    · exact Or.inr ⟨_, d, f, ⟨c, h, rfl⟩, h'⟩
  · rintro (⟨t, h⟩ | ⟨c, t, r, ⟨ps, h, rfl⟩, h'⟩)
    · exact Or.inl ⟨_, h, ⟨rfl, rfl⟩, rfl⟩
    · exact Or.inr ⟨_, h, ⟨rfl, rfl⟩, h'⟩

/-- Everything `m` echoed in epoch `e`. -/
def echoed (x : XS) (e m : Nat) : List Nat :=
  (x.votes.filter (fun v => v.1 == e && v.2.1 == m)).map (·.2.2.1) ++ (x.reports.filter (fun r => r.1 == e && r.2.1 == m)).flatMap (·.2.2.1)

theorem echoed_iff {x : XS} {e m p : Nat} : p ∈ echoed x e m ↔ Voted (abs C x) e m p := by
  simp only [echoed, List.mem_append, List.mem_map, List.mem_filter, List.mem_flatMap, Bool.and_eq_true, beq_iff_eq, Voted, abs]
  constructor
  · rintro (⟨⟨a, b, c, d⟩, ⟨h, rfl, rfl⟩, rfl⟩ | ⟨⟨a, b, c, d, f⟩, ⟨h, rfl, rfl⟩, h'⟩)
    · exact Or.inl ⟨d, h⟩
    · exact Or.inr ⟨_, d, f, ⟨c, h, rfl⟩, h'⟩
  · rintro (⟨t, h⟩ | ⟨c, t, r, ⟨ps, h, rfl⟩, h'⟩)
    · exact Or.inl ⟨_, ⟨h, rfl, rfl⟩, rfl⟩
    · exact Or.inr ⟨_, ⟨h, rfl, rfl⟩, h'⟩

def shares (C : Cfg) (p q : Nat) : Bool := (C.spends p).any fun s => C.usesB q s.1

theorem uses_iff {p n : Nat} : C.usesB p n = true ↔ ∃ s, s ∈ C.spends p ∧ s.1 = n := by
  simp [Cfg.usesB, List.any_eq_true]

theorem shares_iff {p q : Nat} : shares C p q = true ↔ ∃ n, C.usesB p n = true ∧ C.usesB q n = true := by
  simp only [shares, List.any_eq_true]
  constructor
  · rintro ⟨s, h, h'⟩; exact ⟨s.1, uses_iff.2 ⟨s, h, rfl⟩, h'⟩
  · rintro ⟨n, h, h'⟩; obtain ⟨s, a, rfl⟩ := uses_iff.1 h; exact ⟨s, a, h'⟩

def rivalB (C : Cfg) (p q : Nat) : Bool := p != q && (C.spends p).any fun s => C.usesB q s.1 && C.verOf p s.1 == C.verOf q s.1

theorem rivalB_iff {p q : Nat} : rivalB C p q = true ↔ Rival (N := net C) p q := by
  simp only [rivalB, Bool.and_eq_true, bne_iff_ne, List.any_eq_true, beq_iff_eq, Rival]
  constructor
  · rintro ⟨a, s, h, b, c⟩; exact ⟨a, s.1, uses_iff.2 ⟨s, h, rfl⟩, b, c⟩
  · rintro ⟨a, n, h, b, c⟩; obtain ⟨s, h2, rfl⟩ := uses_iff.1 h; exact ⟨a, s, h2, b, c⟩

def matchesB (C : Cfg) (r : XRec) (p : Nat) : Bool := (C.spends p).all fun s => C.verOf p s.1 == r.vers.getD s.1 0

theorem matchesB_iff {r : XRec} {p : Nat} : matchesB C r p = true ↔ Matches (absR C r) p := by
  simp only [matchesB, List.all_eq_true, beq_iff_eq, Matches, absR]
  constructor
  · intro h n u; obtain ⟨s, a, rfl⟩ := uses_iff.1 u; exact h s a
  · intro h s a; exact h s.1 (uses_iff.2 ⟨s, a, rfl⟩)

def permitsB (C : Cfg) (r : XRec) (p : Nat) : Bool :=
  matchesB C r p && r.held.all (fun q => q == p || !shares C p q) && r.spent.all (fun q => !shares C p q)

theorem permitsB_iff {r : XRec} {p : Nat} : permitsB C r p = true ↔ Permits (absR C r) p := by
  simp only [permitsB, Bool.and_eq_true, matchesB_iff, List.all_eq_true, Bool.or_eq_true, beq_iff_eq, Bool.not_eq_true', Permits]
  constructor
  · rintro ⟨⟨a, b⟩, c⟩
    refine ⟨a, fun q n u v => ⟨fun h => ?_, fun h => ?_⟩⟩
    · rcases b q h with h | h
      · exact h
      · rw [shares_iff.2 ⟨n, u, v⟩] at h; cases h
    · have := c q h; rw [shares_iff.2 ⟨n, u, v⟩] at this; cases this
  · rintro ⟨a, b⟩
    refine ⟨⟨a, fun q h => ?_⟩, fun q h => ?_⟩
    · cases e : shares C p q with
      | false => exact Or.inr rfl
      | true => obtain ⟨n, u, v⟩ := shares_iff.1 e; exact Or.inl ((b q n u v).1 h)
    · cases e : shares C p q with
      | false => rfl
      | true => obtain ⟨n, u, v⟩ := shares_iff.1 e; exact absurd h (b q n u v).2

/-- Which rule makes the votes of epoch `e` a valid count: 1, 3, or 0 for none. -/
def judge (C : Cfg) (x : XS) (e p : Nat) : Nat :=
  if p < C.pays.length ∧ e ≤ C.lastOf p ∧ quorumB C (fun m => votedB x e m p) = true then
    if 1 ≤ e ∧ e - 1 ≤ x.closed ∧ permitsB C (x.recs (e - 1)) p = true then 1
    else if 2 ≤ e ∧ e - 2 ≤ x.closed ∧ permitsB C (x.recs (e - 2)) p = true then 3 else 0
  else 0

theorem judge_final {x : XS} {e p : Nat} (h : judge C x e p ≠ 0) : FinalIn (abs C x) e p := by
  unfold judge at h
  split at h
  · rename_i h1
    have q : ∀ k, Quorum ((net C).L k) (fun m => Voted (abs C x) e m p) := fun k =>
      (quorumB_iff.1 h1.2.2).mono fun m => votedB_iff.1
    refine ⟨h1.1, h1.2.1, q e, ?_⟩
    split at h
    · rename_i h2
      exact Or.inl ⟨e - 1, by omega, h2.2.1, permitsB_iff.1 h2.2.2, trivial⟩
    · split at h
      · rename_i h2
        exact Or.inr ⟨e - 2, by omega, h2.2.1, permitsB_iff.1 h2.2.2, trivial, q _⟩
      · exact absurd rfl h
  · exact absurd rfl h

def touchesB (C : Cfg) (Q : List Nat) (p : Nat) : Bool := Q.any (C.usesB p)

theorem touchesB_iff {Q : List Nat} {p : Nat} : touchesB C Q p = true ↔ Touches (N := net C) (fun n => n ∈ Q) p := by
  simp [touchesB, List.any_eq_true, Touches]

/-- Notes tied by a quarrel; `fuel` rounds of following the payments. -/
def tiedB (C : Cfg) (r : XRec) (h : Nat) : Nat → Nat → Bool
  | 0, n => r.held.any fun p => C.usesB p n && (decide (C.lastOf p ≤ h) || r.held.any fun q => p != q && C.usesB q n)
  | f + 1, n => tiedB C r h f n || r.held.any fun p => C.usesB p n && (C.spends p).any fun s => tiedB C r h f s.1

theorem tiedB_sound {r : XRec} {h : Nat} : ∀ {f n}, tiedB C r h f n = true → Tied (absR C r) h n := by
  intro f
  induction f with
  | zero =>
    intro n t
    simp only [tiedB, List.any_eq_true, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, bne_iff_ne] at t
    obtain ⟨p, a, b, c | ⟨q, d, e, g⟩⟩ := t
    · exact .over a b c
    · exact .two a d e b g
  | succ f ih =>
    intro n t
    simp only [tiedB, List.any_eq_true, Bool.and_eq_true, Bool.or_eq_true] at t
    rcases t with t | ⟨p, a, b, s, c, d⟩
    · exact ih t
    · exact .hangs (ih d) a (uses_iff.2 ⟨s, c, rfl⟩) b

def sameHeld (C : Cfg) (Q a b : List Nat) : Bool :=
  a.all (fun p => !touchesB C Q p || b.contains p) && b.all (fun p => !touchesB C Q p || a.contains p)

theorem sameHeld_iff {Q a b : List Nat} (h : sameHeld C Q a b = true) (p : Nat) (t : Touches (N := net C) (fun n => n ∈ Q) p) : p ∈ a ↔ p ∈ b := by
  have t := touchesB_iff.2 t
  simp only [sameHeld, Bool.and_eq_true, List.all_eq_true, Bool.or_eq_true, Bool.not_eq_true', List.contains_iff_mem] at h
  constructor
  · intro g; rcases h.1 p g with e | e
    · rw [t] at e; cases e
    · exact e
  · intro g; rcases h.2 p g with e | e
    · rw [t] at e; cases e
    · exact e

/-- `FreeOK` as a question. -/
def freeB (C : Cfg) (x : XS) (h T : Nat) (Q held' : List Nat) : Bool :=
  let k := x.closed
  let r := x.recs h
  decide (h + 1 ≤ k) && decide (h + 2 ≤ k) && Q.all (tiedB C r h C.notes) &&
  r.held.all (fun p => !touchesB C Q p || (C.spends p).all fun s => Q.contains s.1) &&
  (List.range (k + 1)).all (fun j => decide (j < h) ||
    (Q.all (fun n => (x.recs j).vers.getD n 0 == r.vers.getD n 0) && sameHeld C Q (x.recs j).held r.held)) &&
  sameHeld C Q held' (x.recs k).held && decide (x.clock (h + 2) + C.week ≤ T)

theorem freeB_sound {x : XS} {h T : Nat} {Q held' : List Nat} (g : freeB C x h T Q held' = true) :
    FreeOK (abs C x) h x.closed T (fun n => n ∈ Q) (fun p => p ∈ held') := by
  simp only [freeB, Bool.and_eq_true, decide_eq_true_eq] at g
  obtain ⟨⟨⟨⟨⟨⟨a, b⟩, c⟩, d⟩, e⟩, f⟩, w⟩ := g
  refine ⟨a, b, fun n hn => tiedB_sound (List.all_eq_true.1 c n hn), ?_, ?_, sameHeld_iff f, w, fun _ _ _ _ _ h => h.elim⟩
  · intro p n n' hp u q u'
    have := List.all_eq_true.1 d p hp
    simp only [Bool.or_eq_true, Bool.not_eq_true'] at this
    rcases this with t | t
    · rw [touchesB_iff.2 ⟨n, q, u⟩] at t; cases t
    · obtain ⟨s, hs, rfl⟩ := uses_iff.1 u'
      exact List.contains_iff_mem.1 (List.all_eq_true.1 t s hs)
  · intro j h1 h2
    have := List.all_eq_true.1 e j (List.mem_range.2 (Nat.lt_succ_of_le h2))
    simp only [Bool.or_eq_true, decide_eq_true_eq, Bool.and_eq_true, List.all_eq_true, beq_iff_eq] at this
    rcases this with t | ⟨t, t'⟩
    · omega
    · exact ⟨t, sameHeld_iff t'⟩

/-! ### Steps -/

inductive Ev
  | tick (t : Nat)
  | echo (m p : Nat)
  | forge (m e p : Nat)
  | report (m : Nat)
  | skip (m : Nat)
  | lie (m e t : Nat) (ps : List Nat)
  | close (inc : List Nat) (shown : List (Nat × Nat))  -- members whose reports are taken; payment, epoch of each shown count

/-- May the honest member echo? M1, M2, the last epoch, and M7. -/
def mayEcho (C : Cfg) (x : XS) (m p : Nat) : Bool :=
  let e := x.cur m
  !C.bad.contains m && decide (p < C.pays.length) && decide (e ≤ C.lastOf p) &&
  (echoed x e m).all (fun q => !rivalB C q p) &&
  (e == 0 || (echoed x (e - 1) m).all (fun q => !rivalB C q p || (decide (e - 1 ≤ x.closed) && permitsB C (x.recs (e - 1)) p))) &&
  permitsB C (x.recs x.closed) p

def reportOf (x : XS) (e m : Nat) : Option (List Nat × Nat × Nat) :=
  (x.reports.find? (fun r => r.1 == e && r.2.1 == m)).map (·.2.2)

theorem reportOf_mem {x : XS} {e m : Nat} {r} (h : reportOf x e m = some r) : (e, m, r) ∈ x.reports := by
  simp only [reportOf, Option.map_eq_some_iff] at h
  obtain ⟨⟨a, b, c⟩, h, rfl⟩ := h
  have := List.find?_some h
  simp only [Bool.and_eq_true, beq_iff_eq] at this
  obtain ⟨rfl, rfl⟩ := this
  exact List.mem_of_find?_eq_some h

/-- All that a record says before it is checked. -/
structure Draft where
  T : Nat
  shown : List (Nat × Nat)
  spent : List Nat
  held : List Nat                      -- before a freeing
  h : Nat
  Q : List Nat

def contOf (x : XS) (m : Nat) : List Nat := ((reportOf x (x.closed + 1) m).map (·.1)).getD []
def timeOf (x : XS) (m : Nat) : Nat := ((reportOf x (x.closed + 1) m).map (·.2.1)).getD 0
def trueOf (x : XS) (m : Nat) : Nat := ((reportOf x (x.closed + 1) m).map (·.2.2)).getD 0

def uniq (l : List Nat) : List Nat := l.foldr (fun a r => if r.contains a then r else a :: r) []

theorem mem_uniq {l : List Nat} {a : Nat} : a ∈ uniq l ↔ a ∈ l := by
  induction l with
  | nil => simp [uniq]
  | cons b l ih =>
    show a ∈ (if (uniq l).contains b then uniq l else b :: uniq l) ↔ _
    split
    · rename_i h
      have h := List.contains_iff_mem.1 h
      rw [ih, List.mem_cons]
      exact ⟨Or.inr, fun g => g.elim (fun e => e ▸ ih.1 (e ▸ h)) id⟩
    · simp [ih]

def chanceB (C : Cfg) (x : XS) (p : Nat) : Bool :=
  let k := x.closed
  decide (p < C.pays.length) && decide (k + 1 ≤ C.lastOf p) &&
    (permitsB C (x.recs k) p || (decide (1 ≤ k) && permitsB C (x.recs (k - 1)) p))

theorem chanceB_iff {x : XS} {p : Nat} : chanceB C x p = true ↔ Chance (abs C x) x.closed p := by
  simp only [chanceB, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, permitsB_iff, Chance]
  constructor
  · rintro ⟨⟨a, b⟩, c | ⟨c, d⟩⟩
    · exact ⟨a, b, Or.inl ⟨c, trivial⟩⟩
    · exact ⟨a, b, Or.inr ⟨x.closed - 1, by omega, d, trivial⟩⟩
  · rintro ⟨a, b, ⟨c, _⟩ | ⟨i, c, d, _⟩⟩
    · exact ⟨⟨a, b⟩, Or.inl c⟩
    · refine ⟨⟨a, b⟩, Or.inr ⟨by omega, ?_⟩⟩
      have : x.closed - 1 = i := by omega
      rw [this]; exact d

def spentOf (C : Cfg) (x : XS) (shown : List (Nat × Nat)) : List Nat :=
  uniq ((x.recs x.closed).spent ++ (shown.map (·.1)).filter (matchesB C (x.recs x.closed)))
def heldOf (C : Cfg) (x : XS) (inc spent : List Nat) : List Nat :=
  uniq (((x.recs x.closed).held ++ (inc.flatMap (contOf x)).filter (chanceB C x)).filter fun p =>
    matchesB C (x.recs x.closed) p && !spent.contains p && spent.all fun q => !rivalB C q p)

/-- The weighted middle of the report times, not before the time of the record before. -/
def middle (C : Cfg) (x : XS) (inc : List Nat) : Nat :=
  let ok := fun t => decide (weigh C.mem (fun m => inc.contains m) ≤ 2 * weigh C.mem (fun m => inc.contains m && decide (timeOf x m ≤ t)))
  let ts := (inc.map (timeOf x)).filter ok
  max (ts.foldl min (ts.headD 0)) (x.clock x.closed)

/-- The quarrel around note `n` in the record to come: all notes that hang together with it. -/
def component (C : Cfg) (held : List Nat) (n : Nat) : List Nat :=
  (List.range C.notes).foldl (fun Q _ => (List.range C.notes).filter fun a => Q.contains a ||
    held.any fun p => C.usesB p a && touchesB C Q p) [n]

/-- First record that shows this quarrel as it now stands. -/
def since (C : Cfg) (x : XS) (Q held : List Nat) : Option Nat :=
  let now := x.recs x.closed
  let same := fun j => Q.all (fun n => (x.recs j).vers.getD n 0 == now.vers.getD n 0) && sameHeld C Q (x.recs j).held held
  let run := ((List.range (x.closed + 1)).reverse.takeWhile same).reverse
  run.find? fun h => Q.all (tiedB C (x.recs h) h C.notes)

def draft (C : Cfg) (x : XS) (inc : List Nat) (shown : List (Nat × Nat)) : Draft :=
  let k := x.closed
  let T := middle C x inc
  let named := uniq (inc.flatMap (contOf x))
  let auto := named.filter fun p => quorumB C (fun m => inc.contains m && (contOf x m).contains p) && permitsB C (x.recs k) p && judge C x (k + 1) p != 0
  let shown := shown ++ auto.map fun p => (p, k + 1)
  let spent := spentOf C x shown
  let held := heldOf C x inc spent
  let r : XRec := ⟨(x.recs k).vers, held, spent⟩
  let due := (List.range C.notes).filterMap fun n =>
    if tiedB C r (k + 1) C.notes n then
      match since C x (component C held n) held with
      | some h => if h + 2 + C.weekRecords ≤ k + 1 && x.clock (h + 2) + C.week ≤ T then some (n, h) else none
      | none => none
    else none
  ⟨T, shown, spent, held, (due.map (·.2)).foldl max 0, due.map (·.1)⟩

/-- Everything `Made` asks for, checked on the finished draft. -/
def goodDraft (C : Cfg) (x : XS) (inc : List Nat) (d : Draft) : Bool :=
  let all := weigh C.mem fun m => inc.contains m
  inc.all (fun m => (reportOf x (x.closed + 1) m).isSome && decide (trueOf x m ≤ x.now)) &&
  quorumB C (fun m => inc.contains m) &&
  decide (all ≤ 2 * weigh C.mem fun m => inc.contains m && decide (timeOf x m ≤ d.T)) &&
  (decide (all ≤ 2 * weigh C.mem fun m => inc.contains m && decide (d.T ≤ timeOf x m)) || d.T == x.clock x.closed) &&
  d.shown.all (fun s => decide (s.2 ≤ x.closed + 1) && judge C x s.2 s.1 != 0) &&
  d.Q.all (fun n => decide (n < C.notes)) &&
  d.spent.all (fun p => !touchesB C d.Q p) &&
  (d.Q.isEmpty || freeB C x d.h d.T d.Q d.held)

def finish (C : Cfg) (x : XS) (d : Draft) : XRec :=
  ⟨(List.range C.notes).map fun n => (x.recs x.closed).vers.getD n 0 + if d.Q.contains n then 1 else 0,
   d.held.filter fun p => !touchesB C d.Q p, d.spent⟩

def do_ (C : Cfg) (x : XS) : Ev → Option XS
  | .tick t => if x.now ≤ t then some { x with now := t } else none
  | .echo m p => if mayEcho C x m p then some { x with votes := (x.cur m, m, p, x.now) :: x.votes } else none
  | .forge m e p => if C.bad.contains m then some { x with votes := (e, m, p, x.now) :: x.votes } else none
  | .report m => if !C.bad.contains m && decide (x.cur m ≤ x.closed + 1) then
      some { x with reports := (x.cur m, m, echoed x (x.cur m) m, x.now, x.now) :: x.reports
                    cur := fun m' => if m' = m then x.cur m + 1 else x.cur m' } else none
  | .skip m => if !C.bad.contains m && decide (x.cur m ≤ x.closed) then
      some { x with cur := fun m' => if m' = m then x.cur m + 1 else x.cur m' } else none
  | .lie m e t ps => if C.bad.contains m then some { x with reports := (e, m, ps, t, x.now) :: x.reports } else none
  | .close inc shown =>
      let d := draft C x inc shown
      if goodDraft C x inc { d with spent := spentOf C x d.shown, held := heldOf C x inc (spentOf C x d.shown) } &&
         (x.recs x.closed).vers.length ≤ C.notes then
        let r := finish C x { d with spent := spentOf C x d.shown, held := heldOf C x inc (spentOf C x d.shown) }
        some { x with closed := x.closed + 1
                      recs := fun j => if j = x.closed + 1 then r else x.recs j
                      made := fun j => if j = x.closed + 1 then x.now else x.made j
                      clock := fun j => if j = x.closed + 1 then d.T else x.clock j }
      else none

theorem getD_map_range {n i : Nat} (f : Nat → Nat) : ((List.range n).map f).getD i 0 = if i < n then f i else 0 := by
  by_cases h : i < n
  · simp [List.getD, h]
  · have : (List.range n)[i]? = none := List.getElem?_eq_none (by simp; omega)
    simp [List.getD, h, this]

theorem getD_short {l : List Nat} {i : Nat} (h : l.length ≤ i) : l.getD i 0 = 0 := by simp [List.getD, List.getElem?_eq_none h]

theorem finish_made {x : XS} {inc : List Nat} {d : Draft} (hs : d.spent = spentOf C x d.shown) (hh : d.held = heldOf C x inc d.spent)
    (hv : (x.recs x.closed).vers.length ≤ C.notes) (g : goodDraft C x inc d = true) :
    Made (abs C x) x.closed (absR C (finish C x d)) d.T x.now := by
  simp only [goodDraft, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq, Bool.or_eq_true, beq_iff_eq, bne_iff_ne] at g
  obtain ⟨⟨⟨⟨⟨⟨⟨g1, g2⟩, g3⟩, g4⟩, g5⟩, g6⟩, g7⟩, g8⟩ := g
  have ci : ∀ m, inc.contains m = true ↔ m ∈ inc := fun m => List.contains_iff_mem
  refine ⟨fun m => m ∈ inc, fun m p => p ∈ contOf x m, timeOf x, trueOf x, fun p => p ∈ d.shown.map (·.1), fun n => n ∈ d.Q,
    fun p => p ∈ d.held, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro m h
    obtain ⟨a, b⟩ := g1 m h
    obtain ⟨⟨ps, t, r⟩, e⟩ := Option.isSome_iff_exists.1 a
    refine ⟨⟨ps, ?_, ?_⟩, b⟩
    · have := reportOf_mem e
      simpa [timeOf, trueOf, e] using this
    · simp [contOf, e]
  · exact (quorumB_iff (e := x.closed + 1)).1 g2 |>.mono fun m => (ci m).1
  · simpa only [weigh_eq, Bool.and_eq_true, ci, decide_eq_true_eq] using g3
  · simpa only [weigh_eq, Bool.and_eq_true, ci, decide_eq_true_eq] using g4
  · intro p h
    obtain ⟨s, h2, rfl⟩ := List.mem_map.1 h
    exact ⟨s.2, (g5 s h2).1, judge_final (g5 s h2).2⟩
  · intro p e a h; exact h.elim
  · intro p
    show p ∈ d.spent ↔ p ∈ (x.recs x.closed).spent ∨ _
    rw [hs, spentOf, mem_uniq, List.mem_append, List.mem_filter, matchesB_iff]; rfl
  · intro p
    show p ∈ d.held ↔ _
    rw [hh, heldOf, mem_uniq, List.mem_filter, List.mem_append, List.mem_filter, List.mem_flatMap, chanceB_iff]
    simp only [Bool.and_eq_true, matchesB_iff, List.all_eq_true, Bool.not_eq_true', ← Bool.not_eq_true, List.contains_iff_mem, rivalB_iff]
    constructor
    · rintro ⟨a | ⟨⟨m, a, b⟩, c⟩, ⟨e, f⟩, h⟩
      · exact ⟨Or.inl a, e, f, h⟩
      · exact ⟨Or.inr ⟨c, m, a, b⟩, e, f, h⟩
    · rintro ⟨a | ⟨c, m, a, b⟩, e, f, h⟩
      · exact ⟨Or.inl a, ⟨e, f⟩, h⟩
      · exact ⟨Or.inr ⟨⟨m, a, b⟩, c⟩, ⟨e, f⟩, h⟩
  · intro p
    show p ∈ d.held.filter _ ↔ _
    rw [List.mem_filter, Bool.not_eq_true', ← Bool.not_eq_true, touchesB_iff]
  · intro n
    show (n ∈ d.Q → ((List.range C.notes).map _).getD n 0 = (x.recs x.closed).vers.getD n 0 + 1) ∧
      (¬ n ∈ d.Q → ((List.range C.notes).map _).getD n 0 = (x.recs x.closed).vers.getD n 0)
    rw [getD_map_range]
    constructor
    · intro h; rw [if_pos (g6 n h), if_pos (List.contains_iff_mem.2 h)]
    · intro h
      by_cases l : n < C.notes
      · rw [if_pos l, if_neg (fun e => h (List.contains_iff_mem.1 e)), Nat.add_zero]
      · rw [if_neg l, getD_short (Nat.le_trans hv (Nat.le_of_not_lt l))]
  · intro p t h
    have := g7 p h
    rw [Bool.not_eq_true', ← Bool.not_eq_true, touchesB_iff] at this
    exact this t
  · rcases g8 with h | h
    · left; intro n hn; rw [List.isEmpty_iff.1 h] at hn; simp at hn
    · exact Or.inr ⟨d.h, freeB_sound h⟩

theorem cons_eq {α : Type} {l : List α} {a b : α} : (b ∈ a :: l) = (b ∈ l ∨ b = a) := by
  apply propext; rw [List.mem_cons]; exact or_comm

theorem of_eq {N : Net} {a b c : State N} (h : Step a b) (e : c = b) : Step a c := e ▸ h

/-- One step of the program is one step of the model. -/
theorem do_sound {x y : XS} {ev : Ev} (h : do_ C x ev = some y) : Step (abs C x) (abs C y) := by
  cases ev with
  | tick t =>
    simp only [do_] at h; split at h
    · rename_i g; cases h; exact .tick (abs C x) t g
    · cases h
  | echo m p =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      simp only [mayEcho, Bool.and_eq_true, Bool.not_eq_true', ← Bool.not_eq_true, List.contains_iff_mem, decide_eq_true_eq,
        List.all_eq_true, Bool.or_eq_true, beq_iff_eq, rivalB_iff, permitsB_iff] at g
      obtain ⟨⟨⟨⟨⟨a, b⟩, c⟩, d⟩, e⟩, _⟩ := g
      have st := Step.vote (abs C x) m p x.now a b c ⟨Nat.le_refl _, Nat.le_refl _⟩ (fun q v => d q (echoed_iff.2 v))
        (fun q k hk v r => by
          have hk' : x.cur m = k + 1 := hk
          rcases e with e | e
          · omega
          · rw [hk', Nat.add_sub_cancel] at e
            rcases e q (echoed_iff.2 v) with z | z
            · exact absurd r z
            · exact z) (fun _ _ => Or.inl trivial)
      refine of_eq st ?_
      · unfold abs; congr 1; funext e' m' p' t'; rw [cons_eq]; simp only [Prod.mk.injEq]
    · cases h
  | forge m e p =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      have st := Step.badVote (abs C x) m e p x.now (List.contains_iff_mem.1 g)
      refine of_eq st ?_
      · unfold abs; congr 1; funext e' m' p' t'; rw [cons_eq]; simp only [Prod.mk.injEq]
    · cases h
  | report m =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      simp only [Bool.and_eq_true, Bool.not_eq_true', ← Bool.not_eq_true, List.contains_iff_mem, decide_eq_true_eq] at g
      have st := Step.report (abs C x) m x.now g.1 g.2 ⟨Nat.le_refl _, Nat.le_refl _⟩
      have ec : (fun p => p ∈ echoed x (x.cur m) m) = (fun p => Voted (abs C x) (x.cur m) m p) := funext fun p => propext echoed_iff
      refine of_eq st ?_
      · unfold abs; congr 1
        · funext e' m' c' t' r'
          have : ∀ A B : Prop, (A ↔ B) → A = B := fun _ _ => propext
          apply this
          constructor
          · rintro ⟨ps, h, hc⟩
            rcases List.mem_cons.1 h with h | h
            · simp only [Prod.mk.injEq] at h
              obtain ⟨h1, h2, h3, h4, h5⟩ := h
              exact Or.inr ⟨h1, h2, by rw [hc, h3]; exact ec, h4, h5⟩
            · exact Or.inl ⟨ps, h, hc⟩
          · rintro (⟨ps, h, hc⟩ | ⟨h1, h2, h3, h4, h5⟩)
            · exact ⟨ps, List.mem_cons_of_mem _ h, hc⟩
            · refine ⟨echoed x (x.cur m) m, List.mem_cons.2 (Or.inl ?_), by rw [h3]; exact ec.symm⟩
              rw [h1, h2, h4, h5]
        · funext m'; simp only [bump]
    · cases h
  | skip m =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      simp only [Bool.and_eq_true, Bool.not_eq_true', ← Bool.not_eq_true, List.contains_iff_mem, decide_eq_true_eq] at g
      refine of_eq (.skip (abs C x) m g.1 g.2) ?_
      unfold abs; congr 1
      funext m'; simp only [bump]
    · cases h
  | lie m e t ps =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      have st := Step.badReport (abs C x) m e (fun p => p ∈ ps) t (List.contains_iff_mem.1 g)
      refine of_eq st ?_
      · unfold abs; congr 1
        funext e' m' c' t' r'
        apply propext
        constructor
        · rintro ⟨qs, h, hc⟩
          rcases List.mem_cons.1 h with h | h
          · simp only [Prod.mk.injEq] at h
            obtain ⟨h1, h2, h3, h4, h5⟩ := h
            exact Or.inr ⟨h1, h2, by rw [hc, h3], h4, h5⟩
          · exact Or.inl ⟨qs, h, hc⟩
        · rintro (⟨qs, h, hc⟩ | ⟨h1, h2, h3, h4, h5⟩)
          · exact ⟨qs, List.mem_cons_of_mem _ h, hc⟩
          · exact ⟨ps, List.mem_cons.2 (Or.inl (by rw [h1, h2, h4, h5])), h3⟩
    · cases h
  | close inc shown =>
    simp only [do_] at h; split at h
    · rename_i g; cases h
      simp only [Bool.and_eq_true, decide_eq_true_eq] at g
      have st := Step.close (abs C x) _ _ (finish_made (C := C) (x := x) (inc := inc) rfl rfl g.2 g.1)
      refine Eq.mp ?_ st
      congr 1
      unfold abs; congr 1
      funext j
      by_cases e : j = x.closed + 1 <;> simp [e]
    · cases h

/-- A whole run. -/
def play (C : Cfg) : XS → List Ev → Option XS
  | x, [] => some x
  | x, ev :: evs => (do_ C x ev).bind fun y => play C y evs

theorem abs_begin : abs C begin_ = start (net C) := by
  unfold abs begin_ start; congr 1
  · funext; simp
  · funext; simp
  · funext j; simp [absR, Rec.empty]

/-- **Everything the program does is a run of the proved model.** -/
theorem play_sound {evs : List Ev} {y : XS} (h : play C begin_ evs = some y) : Reach (abs C y) := by
  have key : ∀ evs x, play C x evs = some y → Steps (abs C x) (abs C y) := by
    intro evs
    induction evs with
    | nil => intro x h; simp only [play] at h; cases h; exact .refl _
    | cons ev evs ih =>
      intro x h
      simp only [play, Option.bind_eq_some_iff] at h
      obtain ⟨z, a, b⟩ := h
      exact Steps.trans (.step (.refl _) (do_sound a)) (ih z b)
  have := key evs begin_ h
  rw [abs_begin] at this; exact this

/-- So no vector with crooks below a third contains a double payment. -/
theorem play_no_double {evs : List Ev} {y : XS} (h : play C begin_ evs = some y) (a : 3 * weigh C.mem C.bad.contains < weigh C.mem fun _ => true)
    {p q e k : Nat} (hp : judge C y e p ≠ 0) (hq : judge C y k q ≠ 0) : rivalB C p q = false := by
  have a1 : A1 (net C) := fun _ => by
    simpa only [weigh_eq, List.contains_iff_mem] using a
  have := no_double_payment a1 (play_sound h) ⟨e, judge_final hp⟩ ⟨k, judge_final hq⟩
  rw [← rivalB_iff] at this
  simpa using this

end Vote.Exec
