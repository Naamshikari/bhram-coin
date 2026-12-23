import VoteProof.Main
/-! Eras (docs/VOTE-ENGINE.md on branch `vote`, rules E1 to E4): marks are forgotten after two eras.
Proved: a record with only two trees in memory answers exactly as one that keeps every mark, for every payment whose claims are true and reach
far enough back (`fit`); if they do not reach, it says no. A payment that a record refuses for that reason only cannot be final BY that record, and all
theorems of `Main`, `Week`, `Progress` and `Records` hold for every choice of `fit`. -/

namespace Vote.Eras

/-- The marks of one chain of records. `Mark` holds version and state; `new` is (nothing, version 0). -/
structure Hist where
  Note : Type
  Mark : Type
  new : Mark
  len : Nat                            -- records in an era
  pos : 0 < len
  mark : Nat → Note → Mark             -- what record `r` says when nothing is ever forgotten
  wrote : Nat → Note → Prop            -- record `r` wrote this note into the tree of its era: changed, or copied because it was held (E1)
  first : ∀ n, mark 0 n = new
  same : ∀ r n, ¬ wrote (r + 1) n → mark (r + 1) n = mark r n

variable {H : Hist}

def era (H : Hist) (r : Nat) : Nat := r / H.len

/-- E2: record `r` knows the note: it stands in the tree of its era or of the one before. -/
def Known (H : Hist) (r : Nat) (n : H.Note) : Prop := ∃ i, 0 < i ∧ i ≤ r ∧ era H r ≤ era H i + 1 ∧ H.wrote i n

/-- E2, as it is looked up: the newest entry that is there is what a record with all marks says. -/
theorem newest_entry_is_right {i r : Nat} {n : H.Note} (hi : i ≤ r) (last : ∀ j, i < j → j ≤ r → ¬ H.wrote j n) : H.mark r n = H.mark i n := by
  induction hi with
  | refl => rfl
  | @step r h ih =>
    have h : i ≤ r := h
    have e : H.mark (r + 1) n = H.mark r n := H.same r n (last (r + 1) (by omega) (Nat.le_refl _))
    show H.mark (r + 1) n = _
    rw [e]; exact ih fun j a b => last j a (by omega)

/-- E3: what the claim `until` says: at the end of the eras before `until` the mark was `m`. (`until = 0` claims the mark at birth.)
It is shown by paths in closed trees, which never change. -/
def Claim (H : Hist) (n : H.Note) (until_ : Nat) (m : H.Mark) : Prop := H.mark (until_ * H.len - 1) n = m

/-- **E4 is enough:** a note that record `r` does not know, with a true claim that reaches to the era before, has exactly the claimed mark. -/
theorem unknown_is_as_claimed {r u : Nat} {n : H.Note} {m : H.Mark} (hk : ¬ Known H r n) (h1 : era H r ≤ u + 1) (h2 : u ≤ era H r) (hc : Claim H n u m) :
    H.mark r n = m := by
  rw [← hc]
  have low : u * H.len ≤ r := Nat.le_trans (Nat.mul_le_mul_right _ h2) (Nat.div_mul_le_self r H.len)
  refine newest_entry_is_right (by omega) fun j a b w => hk ⟨j, by omega, b, ?_, w⟩
  have : u ≤ era H j := (Nat.le_div_iff_mul_le H.pos).2 (by omega)
  omega

/-- A payment, note by note: which marks let it pass, and what it claims. -/
structure Slip (H : Hist) where
  uses : H.Note → Prop
  fine : H.Note → H.Mark → Prop        -- "nothing, or held for it alone, in its version"
  until_ : H.Note → Nat
  free : H.Note → H.Mark               -- (nothing, its version)
  freeFine : ∀ n, fine n (free n)

/-- The record that keeps everything. -/
def Permits (r : Nat) (p : Slip H) : Prop := ∀ n, p.uses n → p.fine n (H.mark r n)
/-- E4. -/
def Reaches (r : Nat) (p : Slip H) : Prop := ∀ n, p.uses n → ¬ Known H r n → era H r ≤ p.until_ n + 1
/-- The record with two trees. -/
def PermitsEra (r : Nat) (p : Slip H) : Prop :=
  ∀ n, p.uses n → (Known H r n ∧ p.fine n (H.mark r n)) ∨ (¬ Known H r n ∧ era H r ≤ p.until_ n + 1)

/-- **The same answer.** With true claims, two trees permit exactly what all marks permit, as long as the claims reach far enough back. -/
theorem same_answer {r : Nat} {p : Slip H} (hc : ∀ n, p.uses n → Claim H n (p.until_ n) (p.free n)) (hu : ∀ n, p.uses n → p.until_ n ≤ era H r) :
    PermitsEra r p ↔ Permits r p ∧ Reaches r p := by
  constructor
  · intro h
    refine ⟨fun n u => ?_, fun n u k => ?_⟩
    · rcases h n u with ⟨_, f⟩ | ⟨k, e⟩
      · exact f
      · rw [unknown_is_as_claimed k e (hu n u) (hc n u)]; exact p.freeFine n
    · rcases h n u with ⟨k', _⟩ | ⟨_, e⟩
      · exact absurd k' k
      · exact e
  · rintro ⟨h, e⟩ n u
    by_cases k : Known H r n
    · exact Or.inl ⟨k, h n u⟩
    · exact Or.inr ⟨k, e n u k⟩

/-- **Nothing old becomes valid again:** what a record with all marks refuses, a record with two trees refuses too. So a note that is spent, or
freed to a higher version, is never paid out again by a slip of the old version, in whatever era. -/
theorem nothing_old_comes_back {r : Nat} {p : Slip H} (hc : ∀ n, p.uses n → Claim H n (p.until_ n) (p.free n)) (hu : ∀ n, p.uses n → p.until_ n ≤ era H r)
    (h : ¬ Permits r p) : ¬ PermitsEra r p := fun g => h ((same_answer hc hu).1 g).1

/-- **An owner who proves the newest closed era is never refused** for the reason that marks were forgotten. -/
theorem fresh_claim_reaches {r : Nat} {p : Slip H} (h : ∀ n, p.uses n → era H r ≤ p.until_ n + 1) : Reaches r p := fun n u _ => h n u

/-- What the block looks at when it decides to HOLD (S2, `Draft::view` in records.rs at c79cb68): the marks of record `k` in three trees, with the
claim that the NEXT record's era less two asks for. -/
def KnownThree (H : Hist) (k : Nat) (n : H.Note) : Prop := ∃ i, 0 < i ∧ i ≤ k ∧ era H k ≤ era H i + 2 ∧ H.wrote i n

/-- **Three trees tell the truth:** a note that is in none of them, with a true claim that long, has the claimed mark. -/
theorem hold_sees_right {k u : Nat} {n : H.Note} {m : H.Mark} (hk : ¬ KnownThree H k n) (h1 : era H (k + 1) ≤ u + 2) (h2 : u ≤ era H k) (hc : Claim H n u m) :
    H.mark k n = m := by
  rw [← hc]
  have low : u * H.len ≤ k := Nat.le_trans (Nat.mul_le_mul_right _ h2) (Nat.div_mul_le_self k H.len)
  have mono : era H k ≤ era H (k + 1) := Nat.div_le_div_right (Nat.le_succ k)
  refine newest_entry_is_right (by omega) fun j a b w => hk ⟨j, by omega, b, ?_, w⟩
  have : u ≤ era H j := (Nat.le_div_iff_mul_le H.pos).2 (by omega)
  omega

/-- **And they never ask more** than the record that gave the chance did, be it `k` or the one before: nothing that can be final is dropped at the turn of
an era. Eras need at least two records (the code takes three). -/
theorem hold_asks_no_more (h2 : 2 ≤ H.len) {k u : Nat} (h : era H k ≤ u + 1 ∨ era H (k - 1) ≤ u + 1) : era H (k + 1) ≤ u + 2 := by
  have step : era H (k + 1) ≤ era H (k - 1) + 1 := by
    have : (k + 1) / H.len ≤ (k - 1 + H.len) / H.len := Nat.div_le_div_right (by omega)
    rwa [Nat.add_div_right _ H.pos] at this
  have : era H (k - 1) ≤ era H k := Nat.div_le_div_right (Nat.sub_le k 1)
  omega

/-- The trap: the reason for a count can be record `r`, while the NEXT record, the first of a new era, no longer permits the payment, although
nothing at all has happened to its note. If holding were decided by the newest record alone, a final payment would be lost. Eras of two records;
record 3 permits, record 4 does not. -/
theorem next_record_may_refuse : ∃ (H : Hist) (p : Slip H), (∀ n, p.uses n → Claim H n (p.until_ n) (p.free n)) ∧
    PermitsEra 3 p ∧ Permits 4 p ∧ ¬ PermitsEra 4 p := by
  refine ⟨⟨Unit, Unit, (), 2, by decide, fun _ _ => (), fun _ _ => False, fun _ => rfl, fun _ _ _ => rfl⟩,
    ⟨fun _ => True, fun _ _ => True, fun _ => 0, fun _ => (), fun _ => trivial⟩, fun _ _ => rfl, ?_, fun _ _ => trivial, ?_⟩
  · exact fun n _ => Or.inr ⟨fun ⟨_, _, _, _, w⟩ => w, by show 3 / 2 ≤ 0 + 1; decide⟩
  · intro h
    rcases h () trivial with ⟨⟨_, _, _, _, w⟩, _⟩ | ⟨_, e⟩
    · exact w
    · have : (4 / 2 : Nat) ≤ 0 + 1 := e
      exact absurd this (by decide)

end Vote.Eras
