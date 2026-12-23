import VoteProof.Weight
/-! A zone: a small ledger beside the main network, run by witnesses. Here ALL its witnesses are crooked and write what they like.
Rules Z1 to Z4 of docs/CHRONOFOLD-VOTE.md, section 7. Main members check every step from the posted data before they sign its root;
a block books one signed successor of the last booked root; the reserve pays exits from booked roots only. -/

namespace Vote.Zone
open Classical

structure ZNet where
  Member : Type
  Acct : Type                          -- accounts in the zone
  Order : Type                         -- signed orders; each has its own number, so two equal payments are two orders
  src : Order → Acct
  dst : Order → Option Acct            -- `none`: out of the zone, paid from the reserve
  val : Order → Nat
  given : Order → Prop                 -- the owner of `src` really signed it (signatures cannot be forged)
  Root : Type
  L : List (Member × Nat)              -- the main members with their bonds; one list, kept fixed here
  bad : Member → Prop
  posted : Root → Prop                 -- the data behind the root lies open

variable {Z : ZNet}

/-- What stands behind a root. -/
structure Book (Z : ZNet) where
  bal : Z.Acct → Nat
  used : List Z.Order                  -- orders carried out, in order
  taken : Nat                          -- how many of the deposits are credited, in order

def Book.empty (Z : ZNet) : Book Z := ⟨fun _ => 0, [], 0⟩

noncomputable def put (f : Z.Acct → Nat) (a : Z.Acct) (v : Nat) : Z.Acct → Nat := fun b => if b = a then f b + v else f b
noncomputable def cut (f : Z.Acct → Nat) (a : Z.Acct) (v : Nat) : Z.Acct → Nat := fun b => if b = a then f b - v else f b

/-- One correct change of the zone's book, checked by anybody from the data. `deps` are the deposits that are *spent* on the main network. -/
inductive Change (deps : List (Z.Acct × Nat)) : Book Z → Book Z → Prop
  | move (b : Book Z) (o a) : Z.given o → ¬ o ∈ b.used → Z.val o ≤ b.bal (Z.src o) → Z.dst o = some a →
      Change deps b ⟨put (cut b.bal (Z.src o) (Z.val o)) a (Z.val o), b.used ++ [o], b.taken⟩
  | leave (b : Book Z) (o) : Z.given o → ¬ o ∈ b.used → Z.val o ≤ b.bal (Z.src o) → Z.dst o = none →
      Change deps b ⟨cut b.bal (Z.src o) (Z.val o), b.used ++ [o], b.taken⟩
  | credit (b : Book Z) (a v) : deps[b.taken]? = some (a, v) → Change deps b ⟨put b.bal a v, b.used, b.taken + 1⟩

/-- A step of a zone: any number of changes. -/
inductive Changes (deps : List (Z.Acct × Nat)) : Book Z → Book Z → Prop
  | refl (b) : Changes deps b b
  | step {a b c} : Changes deps a b → Change deps b c → Changes deps a c

/-- Exits in the order in which they were carried out. -/
def exits (b : Book Z) : List Z.Order := b.used.filter fun o => (Z.dst o).isNone

def sumO (Z : ZNet) : List Z.Order → Nat
  | [] => 0
  | o :: l => Z.val o + sumO Z l

/-- The main network. -/
structure State (Z : ZNet) where
  deps : List (Z.Acct × Nat)           -- deposits so far
  reserve : Nat
  signs : Z.Member → Z.Root → Z.Root → Prop   -- member, old root, new root
  booked : Z.Root
  paid : Nat                           -- how many exits of the booked root were paid

def sumD {Z : ZNet} : List (Z.Acct × Nat) → Nat
  | [] => 0
  | (_, v) :: l => v + sumD l

/-- `book r` is what stands behind root `r` (a hash that does not collide). -/
inductive Step (book : Z.Root → Book Z) : State Z → State Z → Prop
  | deposit (s a v) : Step book s { s with deps := s.deps ++ [(a, v)], reserve := s.reserve + v }
  /-- Z1, Z2: an honest member has the data and has checked every change. He may sign several successors. -/
  | sign (s m r r') : ¬ Z.bad m → Z.posted r' → Changes s.deps (book r) (book r') →
      Step book s { s with signs := fun m' a b => s.signs m' a b ∨ (m' = m ∧ a = r ∧ b = r') }
  | badSign (s m r r') : Z.bad m → Step book s { s with signs := fun m' a b => s.signs m' a b ∨ (m' = m ∧ a = r ∧ b = r') }
  /-- Z3. -/
  | book (s r') : Quorum Z.L (fun m => s.signs m s.booked r') → Step book s { s with booked := r' }
  /-- Z4: the next exit of the booked root is paid. NOTHING here asks whether the reserve is enough. -/
  | pay (s o) : (exits (book s.booked))[s.paid]? = some o → Step book s { s with reserve := s.reserve - Z.val o, paid := s.paid + 1 }

inductive Reach (book : Z.Root → Book Z) (r0 : Z.Root) : State Z → Prop
  | start : Reach book r0 ⟨[], 0, fun _ _ _ => False, r0, 0⟩
  | step {s t} : Reach book r0 s → Step book s t → Reach book r0 t

/-! ### What a correct change keeps -/

theorem sumO_append (a b : List Z.Order) : sumO Z (a ++ b) = sumO Z a + sumO Z b := by
  induction a with
  | nil => simp [sumO]
  | cons o l ih => simp [sumO, ih]; omega

theorem sumD_append (a b : List (Z.Acct × Nat)) : sumD (a ++ b) = sumD a + sumD b := by
  induction a with
  | nil => simp [sumD]
  | cons o l ih => obtain ⟨x, v⟩ := o; simp [sumD, ih]; omega

/-- What the orders took from an account, and what orders and deposits brought it. -/
noncomputable def out (a : Z.Acct) (l : List Z.Order) : Nat := sumO Z (l.filter fun o => decide (Z.src o = a))
noncomputable def inn (a : Z.Acct) (l : List Z.Order) : Nat := sumO Z (l.filter fun o => decide (Z.dst o = some a))
noncomputable def dep (a : Z.Acct) (l : List (Z.Acct × Nat)) : Nat := sumD (l.filter fun d => decide (d.1 = a))

/-- The book of an honest zone. `accts` is any list of accounts without doubles. -/
structure True_ (deps : List (Z.Acct × Nat)) (b : Book Z) : Prop where
  enough : b.taken ≤ deps.length
  once : b.used.Nodup
  given : ∀ o, o ∈ b.used → Z.given o
  /-- Every account holds exactly what came in less what its owner sent. -/
  exact_ : ∀ a, b.bal a + out a b.used = inn a b.used + dep a (deps.take b.taken)
  /-- All balances together and all exits are the deposits. -/
  whole : ∀ accts : List Z.Acct, accts.Nodup → (accts.map b.bal).sum + sumO Z (exits b) ≤ sumD (deps.take b.taken)

theorem sum_put {f : Z.Acct → Nat} {a v} : ∀ {l : List Z.Acct}, l.Nodup → (l.map (put f a v)).sum = (l.map f).sum + if a ∈ l then v else 0 := by
  intro l
  induction l with
  | nil => intro _; simp
  | cons b l ih =>
    intro h
    obtain ⟨h1, h2⟩ := List.nodup_cons.1 h
    have := ih h2
    by_cases e : b = a
    · subst e; simp [put, h1] at this ⊢; omega
    · have e' : ¬ a = b := fun x => e x.symm
      simp [put, e, e'] at this ⊢; omega

theorem sum_cut {f : Z.Acct → Nat} {a v} (hv : v ≤ f a) : ∀ {l : List Z.Acct}, l.Nodup → (l.map (cut f a v)).sum + (if a ∈ l then v else 0) = (l.map f).sum := by
  intro l
  induction l with
  | nil => intro _; simp
  | cons b l ih =>
    intro h
    obtain ⟨h1, h2⟩ := List.nodup_cons.1 h
    have := ih h2
    by_cases e : b = a
    · subst e; simp [cut, h1] at this ⊢; omega
    · have e' : ¬ a = b := fun x => e x.symm
      simp [cut, e, e'] at this ⊢; omega

theorem nodup_snoc {l : List Z.Order} {o} (h : l.Nodup) (n : ¬ o ∈ l) : (l ++ [o]).Nodup := by
  induction l with
  | nil => simp
  | cons a l ih =>
    simp only [List.nodup_cons, List.mem_cons, not_or, List.cons_append, List.mem_append, List.mem_nil_iff, or_false] at h n ⊢
    exact ⟨⟨h.1, fun e => n.1 e.symm⟩, ih h.2 n.2⟩

theorem take_succ_get {α : Type} {l : List α} {n : Nat} {x : α} (h : l[n]? = some x) : l.take (n + 1) = l.take n ++ [x] := by
  rw [List.take_succ, h]; rfl

theorem change_true {deps : List (Z.Acct × Nat)} {b c : Book Z} (t : True_ deps b) (h : Change deps b c) : True_ deps c := by
  cases h with
  | move o a g n v d =>
    refine ⟨t.enough, nodup_snoc t.once n, ?_, ?_, ?_⟩
    · intro o' h; rcases List.mem_append.1 h with h | h
      · exact t.given o' h
      · simp at h; exact h ▸ g
    · intro x
      have := t.exact_ x
      simp only [out, inn, List.filter_append, sumO_append] at this ⊢
      by_cases h1 : x = Z.src o <;> by_cases h2 : x = a
      · subst h1; simp [put, cut, d, h2, sumO]; rw [← h2]; omega
      · have h3 : ¬ a = x := fun e => h2 e.symm
        subst h1; simp [put, cut, d, h2, h3, sumO]; omega
      · have h3 : ¬ Z.src o = x := fun e => h1 e.symm
        subst h2; simp [put, cut, d, h1, h3, sumO]; omega
      · have h3 : ¬ Z.src o = x := fun e => h1 e.symm
        have h4 : ¬ a = x := fun e => h2 e.symm
        simp [put, cut, d, h1, h2, h3, h4, sumO]; omega
    · intro l nl
      have w := t.whole l nl
      have p := sum_put (f := cut b.bal (Z.src o) (Z.val o)) (a := a) (v := Z.val o) nl
      have q := sum_cut (f := b.bal) (a := Z.src o) (v := Z.val o) v nl
      have e : exits (⟨put (cut b.bal (Z.src o) (Z.val o)) a (Z.val o), b.used ++ [o], b.taken⟩ : Book Z) = exits b := by simp [exits, d]
      rw [e]; dsimp only
      -- if only the receiver is in the list, look at the list with the sender in it
      by_cases h1 : Z.src o ∈ l
      · simp only [h1, if_true] at q; show _ + _ ≤ _; split at p <;> omega
      · by_cases h2 : a ∈ l
        · have w2 := t.whole (Z.src o :: l) (List.nodup_cons.2 ⟨h1, nl⟩)
          simp only [h1, h2, if_true, if_false, List.map_cons, List.sum_cons] at p q w2
          show _ + _ ≤ _; omega
        · simp only [h1, h2, if_false] at p q; show _ + _ ≤ _; omega
  | leave o g n v d =>
    refine ⟨t.enough, nodup_snoc t.once n, ?_, ?_, ?_⟩
    · intro o' h; rcases List.mem_append.1 h with h | h
      · exact t.given o' h
      · simp at h; exact h ▸ g
    · intro x
      have := t.exact_ x
      simp only [out, inn, List.filter_append, sumO_append] at this ⊢
      by_cases h1 : x = Z.src o
      · subst h1; simp [cut, d, sumO]; omega
      · have h3 : ¬ Z.src o = x := fun e => h1 e.symm
        simp [cut, d, h1, h3, sumO]; omega
    · intro l nl
      have w := t.whole l nl
      have q := sum_cut (f := b.bal) (a := Z.src o) (v := Z.val o) v nl
      have e : exits (⟨cut b.bal (Z.src o) (Z.val o), b.used ++ [o], b.taken⟩ : Book Z) = exits b ++ [o] := by simp [exits, d]
      rw [e, sumO_append]
      by_cases h1 : Z.src o ∈ l
      · simp only [h1, if_true] at q; simp only [sumO]; show _ + _ ≤ _; omega
      · have w2 := t.whole (Z.src o :: l) (List.nodup_cons.2 ⟨h1, nl⟩)
        simp only [h1, if_false, List.map_cons, List.sum_cons] at q w2
        simp only [sumO]; show _ + _ ≤ _; omega
  | credit a v d =>
    have hl := (List.getElem?_eq_some_iff.1 d).1
    refine ⟨hl, t.once, t.given, ?_, ?_⟩
    · intro x
      have := t.exact_ x
      show put b.bal a v x + _ = _ + dep x (deps.take (b.taken + 1))
      rw [take_succ_get d]
      simp only [dep, List.filter_append, sumD_append] at this ⊢
      by_cases h1 : x = a
      · subst h1; simp [put, sumD]; omega
      · have h2 : ¬ a = x := fun e => h1 e.symm
        simp [put, h1, h2, sumD]; omega
    · intro l nl
      have w := t.whole l nl
      have p := sum_put (f := b.bal) (a := a) (v := v) nl
      show _ + sumO Z (exits b) ≤ sumD (deps.take (b.taken + 1))
      rw [take_succ_get d, sumD_append]
      simp only [sumD]
      split at p <;> omega

theorem changes_true {deps : List (Z.Acct × Nat)} {b c : Book Z} (t : True_ deps b) (h : Changes deps b c) : True_ deps c := by
  induction h with
  | refl => exact t
  | step _ h ih => exact change_true ih h

/-- Orders are only added at the end, so exits already paid keep their place. -/
theorem changes_used {deps : List (Z.Acct × Nat)} {b c : Book Z} (h : Changes deps b c) : ∃ l, c.used = b.used ++ l := by
  induction h with
  | refl => exact ⟨[], by simp⟩
  | step _ h ih =>
    obtain ⟨l, e⟩ := ih
    cases h with
    | move o => exact ⟨l ++ [o], by simp [e]⟩
    | leave o => exact ⟨l ++ [o], by simp [e]⟩
    | credit => exact ⟨l, e⟩

theorem more_deps {deps d : List (Z.Acct × Nat)} {b c : Book Z} (h : Changes deps b c) : Changes (deps ++ d) b c := by
  induction h with
  | refl => exact .refl _
  | step _ h ih =>
    refine .step ih ?_
    cases h with
    | move o a g n v e => exact .move _ o a g n v e
    | leave o g n v e => exact .leave _ o g n v e
    | credit a v e =>
      refine .credit _ a v ?_
      rw [List.getElem?_append_left (List.getElem?_eq_some_iff.1 e).1]; exact e

theorem true_more {deps d : List (Z.Acct × Nat)} {b : Book Z} (t : True_ deps b) : True_ (deps ++ d) b := by
  have e : (deps ++ d).take b.taken = deps.take b.taken := List.take_append_of_le_length t.enough
  exact ⟨by have := t.enough; simp; omega, t.once, t.given, fun a => by rw [e]; exact t.exact_ a, fun l h => by rw [e]; exact t.whole l h⟩

/-! ### The results -/

structure Inv (book : Z.Root → Book Z) (s : State Z) : Prop where
  booked : True_ s.deps (book s.booked)
  signed : ∀ m r r', ¬ Z.bad m → s.signs m r r' → Changes s.deps (book r) (book r')
  few : s.paid ≤ (exits (book s.booked)).length
  money : s.reserve + sumO Z ((exits (book s.booked)).take s.paid) = sumD s.deps

theorem prefix_le (l : List Z.Order) (n : Nat) : sumO Z (l.take n) ≤ sumO Z l := by
  have := sumO_append (l.take n) (l.drop n)
  rw [List.take_append_drop] at this; omega

theorem prefix_le_d (l : List (Z.Acct × Nat)) (n : Nat) : sumD (l.take n) ≤ sumD l := by
  have := sumD_append (l.take n) (l.drop n)
  rw [List.take_append_drop] at this; omega

theorem inv {book : Z.Root → Book Z} {r0 : Z.Root} (h0 : book r0 = Book.empty Z) (a1 : 3 * wt Z.L Z.bad ≤ total Z.L)
    {s : State Z} (h : Reach book r0 s) : Inv book s := by
  induction h with
  | start =>
    refine ⟨?_, fun _ _ _ _ h => h.elim, Nat.zero_le _, by simp [sumO, sumD]⟩
    show True_ [] (book r0)
    rw [h0]
    have z : ∀ l : List Z.Acct, (l.map (fun _ => 0)).sum = 0 := by intro l; induction l <;> simp_all
    exact ⟨Nat.le_refl _, by simp [Book.empty], by simp [Book.empty], fun a => by simp [Book.empty, out, inn, dep, sumO, sumD],
      fun l _ => by simp only [Book.empty, exits]; rw [z]; simp [sumO]⟩
  | @step s t _ st i =>
    cases st with
    | deposit a v =>
      refine ⟨true_more i.booked, fun m r r' h h' => more_deps (i.signed m r r' h h'), i.few, ?_⟩
      have := i.money
      show s.reserve + v + _ = sumD (s.deps ++ [(a, v)])
      rw [sumD_append]; simp only [sumD]; omega
    | sign m r r' _ _ hc =>
      refine ⟨i.booked, fun m' a b h h' => ?_, i.few, i.money⟩
      rcases h' with h' | ⟨_, rfl, rfl⟩
      · exact i.signed m' a b h h'
      · exact hc
    | badSign m r r' hb =>
      refine ⟨i.booked, fun m' a b h h' => ?_, i.few, i.money⟩
      rcases h' with h' | ⟨rfl, _, _⟩
      · exact i.signed m' a b h h'
      · exact absurd hb h
    | book r' q =>
      obtain ⟨m, h, nb⟩ := quorum_honest a1 q
      have c := i.signed m _ _ nb h
      obtain ⟨l, e⟩ := changes_used c
      have e' : exits (book r') = exits (book s.booked) ++ l.filter fun o => (Z.dst o).isNone := by simp [exits, e]
      refine ⟨changes_true i.booked c, i.signed, ?_, ?_⟩
      · have := i.few; show s.paid ≤ (exits (book r')).length; rw [e']; simp; omega
      · show s.reserve + sumO Z ((exits (book r')).take s.paid) = _
        rw [e', List.take_append_of_le_length i.few]; exact i.money
    | pay o h =>
      have hl := (List.getElem?_eq_some_iff.1 h).1
      refine ⟨i.booked, i.signed, hl, ?_⟩
      show s.reserve - Z.val o + sumO Z ((exits (book s.booked)).take (s.paid + 1)) = _
      have m := i.money
      have w := i.booked.whole [] (by simp)
      have p := prefix_le (exits (book s.booked)) (s.paid + 1)
      have d := prefix_le_d s.deps (book s.booked).taken
      rw [take_succ_get h, sumO_append] at p ⊢
      simp only [sumO, List.map_nil, List.sum_nil] at p w ⊢
      omega

/-- **The reserve is always enough** for the exit that is next, and beyond that for every balance in the booked root:
the reserve covers all balances and all exits not paid yet. -/
theorem reserve_covers_all {book : Z.Root → Book Z} {r0 : Z.Root} (h0 : book r0 = Book.empty Z) (a1 : 3 * wt Z.L Z.bad ≤ total Z.L)
    {s : State Z} (h : Reach book r0 s) (accts : List Z.Acct) (nd : accts.Nodup) :
    (accts.map (book s.booked).bal).sum + sumO Z ((exits (book s.booked)).drop s.paid) ≤ s.reserve := by
  have i := inv h0 a1 h
  have w := i.booked.whole accts nd
  have d := prefix_le_d s.deps (book s.booked).taken
  have e := sumO_append ((exits (book s.booked)).take s.paid) ((exits (book s.booked)).drop s.paid)
  rw [List.take_append_drop] at e
  have := i.money
  omega

/-- **Nobody takes the reserve:** every exit that is paid was signed by the owner of the account, is paid once,
and his account had the money: it had been brought there by deposits and by orders of others. -/
theorem only_owners_take {book : Z.Root → Book Z} {r0 : Z.Root} (h0 : book r0 = Book.empty Z) (a1 : 3 * wt Z.L Z.bad ≤ total Z.L)
    {s : State Z} (h : Reach book r0 s) :
    (book s.booked).used.Nodup ∧ (∀ o, o ∈ exits (book s.booked) → Z.given o) ∧
    ∀ a, (book s.booked).bal a + out a (book s.booked).used = inn a (book s.booked).used + dep a (s.deps.take (book s.booked).taken) := by
  have i := inv h0 a1 h
  exact ⟨i.booked.once, fun o ho => i.booked.given o (List.mem_filter.1 ho).1, i.booked.exact_⟩

/-- **An account whose owner signed nothing loses nothing:** it holds all deposits credited to it and all that others sent. -/
theorem silent_owner_keeps {book : Z.Root → Book Z} {r0 : Z.Root} (h0 : book r0 = Book.empty Z) (a1 : 3 * wt Z.L Z.bad ≤ total Z.L)
    {s : State Z} (h : Reach book r0 s) {a : Z.Acct} (ha : ∀ o, Z.given o → Z.src o ≠ a) :
    dep a (s.deps.take (book s.booked).taken) ≤ (book s.booked).bal a := by
  obtain ⟨_, _, e⟩ := only_owners_take h0 a1 h
  have i := inv h0 a1 h
  have z : out a (book s.booked).used = 0 := by
    have : (book s.booked).used.filter (fun o => decide (Z.src o = a)) = [] := by
      rw [List.filter_eq_nil_iff]; intro o ho; simpa using ha o (i.booked.given o ho)
    simp [out, this, sumO]
  have := e a
  omega

/-- **Nobody is locked in:** the data behind every booked root, after the first, lay open to an honest member. -/
theorem data_is_open {book : Z.Root → Book Z} {r0 : Z.Root} (a1 : 3 * wt Z.L Z.bad ≤ total Z.L)
    {s : State Z} (h : Reach book r0 s) : s.booked = r0 ∨ Z.posted s.booked := by
  have key : (s.booked = r0 ∨ Z.posted s.booked) ∧ ∀ m r r', ¬ Z.bad m → s.signs m r r' → Z.posted r' := by
    induction h with
    | start => exact ⟨Or.inl rfl, fun _ _ _ _ h => h.elim⟩
    | step _ st i =>
      cases st with
      | deposit => exact i
      | sign m r r' _ hp _ =>
        exact ⟨i.1, fun m' a b h h' => h'.elim (i.2 m' a b h) (fun h => h.2.2 ▸ hp)⟩
      | badSign m r r' hb =>
        exact ⟨i.1, fun m' a b h h' => h'.elim (i.2 m' a b h) (fun h' => absurd (h'.1 ▸ hb) h)⟩
      | book r' q =>
        obtain ⟨m, h, nb⟩ := quorum_honest a1 q
        exact ⟨Or.inr (i.2 m _ _ nb h), i.2⟩
      | pay => exact i
  exact key.1

end Vote.Zone
