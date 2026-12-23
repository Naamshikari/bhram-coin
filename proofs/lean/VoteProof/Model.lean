import VoteProof.Weight
/-! The rules of docs/CHRONOFOLD-VOTE.md as a machine that takes one step at a time.
Letters M1, S2, P3 ... are the names of the rules there. Epochs count from 1; record 0 is the empty record. -/

namespace Vote

/-- The world in which the rules run. Everything here is arbitrary: the theorems hold for every choice. -/
structure Net where
  Member : Type                      -- a vote key. A member with a lost disk (M4) is one that takes no more steps; his new key is another member
  Note : Type
  Pay : Type
  L : Nat → List (Member × Nat)      -- member list with bonds, free to change completely from epoch to epoch
  bad : Member → Prop                -- crooked: does whatever it likes. A key that is stolen LATER counts as crooked from the start
  uses : Pay → Note → Prop           -- the notes a payment spends
  ver : Pay → Note → Nat             -- the version of each note that the slip names
  last : Pay → Nat                   -- last epoch of the payment
  outs : Pay → Note → Prop           -- the notes a payment makes
  born : Note → Prop                 -- notes made by blocks (first coins, emission), not by payments
  sound : Pay → Prop                 -- what a member can check alone (M1): owner's slip or private proof, sums, network id
  fit : Nat → Pay → Prop             -- eras, E4: the claims of the payment reach far enough back for record `r`. With all marks kept: always true (see Eras)
  bars : Nat → Pay → Prop            -- record `r` bars the payment: its owner is being recovered and the everyday key signed it
  barsFit : ∀ r p, bars r p → ¬ fit r p
  c : Nat                            -- greatest error of the clock of an honest member or payee
  D : Nat                            -- payee's day (P3)
  S : Nat                            -- time within which a paid payee gets his count into a block (A4)
  W : Nat                            -- the week (section 6)
  lag : Nat                          -- the week is counted from the time written in record `h + lag`, where `h` is the first record that shows the quarrel

/-- A record (rule S2). `held p` stands for "p is written as held at every note of p", `spent p` likewise.
S2 and S3 always write a payment at all its notes or at none, so one mark per payment is the same thing. -/
structure Rec (N : Net) where
  ver : N.Note → Nat
  held : N.Pay → Prop
  spent : N.Pay → Prop

def Rec.empty (N : Net) : Rec N := ⟨fun _ => 0, fun _ => False, fun _ => False⟩

variable {N : Net}

/-- Two different payments with a note in common, in the same version. -/
def Rival (x y : N.Pay) : Prop := x ≠ y ∧ ∃ n, N.uses x n ∧ N.uses y n ∧ N.ver x n = N.ver y n

/-- The payment names the running version of all its notes. -/
def Matches (r : Rec N) (p : N.Pay) : Prop := ∀ n, N.uses p n → N.ver p n = r.ver n

/-- The record permits the payment: every note says "nothing" or "held for p alone", in p's version.
(The last epoch is asked for separately.) -/
def Permits (r : Rec N) (p : N.Pay) : Prop :=
  Matches r p ∧ ∀ q n, N.uses p n → N.uses q n → (r.held q → q = p) ∧ ¬ r.spent q

/-- The payment spends a note of the set `Q`. -/
def Touches (Q : N.Note → Prop) (p : N.Pay) : Prop := ∃ n, Q n ∧ N.uses p n

/-- Notes of a quarrel in record `h` (section 6): a note held for two payments, or for one that ran out or is barred,
and every note that hangs on a payment of such a note. -/
inductive Tied (r : Rec N) (h : Nat) : N.Note → Prop
  | two {n p q} : r.held p → r.held q → p ≠ q → N.uses p n → N.uses q n → Tied r h n
  | over {n p} : r.held p → N.uses p n → N.last p ≤ h → Tied r h n
  | barred {n p} : r.held p → N.uses p n → N.bars h p → Tied r h n
  | hangs {n n' p} : Tied r h n → r.held p → N.uses p n → N.uses p n' → Tied r h n'

structure State (N : Net) where
  now : Nat                                               -- true time; nobody reads it
  vote : Nat → N.Member → N.Pay → Nat → Prop              -- epoch, member, payment, time written in the vote
  report : Nat → N.Member → (N.Pay → Prop) → Nat → Nat → Prop -- epoch, member, payments in it, time written in it, true time
  cur : N.Member → Nat                                    -- running epoch of an honest member
  closed : Nat                                            -- number of the newest record
  rcd : Nat → Rec N                                       -- the records
  made : Nat → Nat                                        -- true time at which a record was made
  clock : Nat → Nat                                       -- time written in a record (S4)
  accepted : N.Pay → Nat → Nat → Prop                     -- a payee took a count: payment, epoch, true time
  kept : N.Pay → Nat → Nat → Prop                         -- an honest keeper, or the payee's own wallet while it is online, has a valid count on his disk: payment, epoch, since when

/-- The member signed that he echoes `p` in epoch `e`: in a vote or in his report, which is his last vote. -/
def Voted (s : State N) (e : Nat) (m : N.Member) (p : N.Pay) : Prop :=
  (∃ t, s.vote e m p t) ∨ ∃ c t r, s.report e m c t r ∧ c p

/-- P1: a valid count. `V` are the members whose votes the payee holds, all of epoch `e`.
First case C1, second case C3. A payment without a good slip is none, with whatever votes. (A payee may also refuse more than this; that only removes counts.) -/
def Count (s : State N) (V : N.Member → Prop) (e : Nat) (p : N.Pay) : Prop :=
  N.sound p ∧ e ≤ N.last p ∧ Quorum (N.L e) V ∧
  ((∃ k, e = k + 1 ∧ k ≤ s.closed ∧ Permits (s.rcd k) p ∧ N.fit k p) ∨
   (∃ k, e = k + 2 ∧ k ≤ s.closed ∧ Permits (s.rcd k) p ∧ N.fit k p ∧ Quorum (N.L (k + 1)) V))

/-- Final in epoch `e`: a valid count EXISTS among all votes ever signed, whether anybody saw it or not. -/
def FinalIn (s : State N) (e : Nat) (p : N.Pay) : Prop := Count s (fun m => Voted s e m p) e p
def Final (s : State N) (p : N.Pay) : Prop := ∃ e, FinalIn s e p

/-- `a` and `b` are at most `d` apart. -/
def Near (a b d : Nat) : Prop := a ≤ b + d ∧ b ≤ a + d

/-- When may the notes `Q` be freed by the record after record `k`, whose time is `T`? (section 6)
`h` is a record that shows the quarrel. `held'` is what would be held without the freeing. -/
def FreeOK (s : State N) (h k T : Nat) (Q : N.Note → Prop) (held' : N.Pay → Prop) : Prop :=
  h + 1 ≤ k ∧ h + N.lag ≤ k ∧
  (∀ n, Q n → Tied (s.rcd h) h n) ∧
  (∀ p n n', (s.rcd h).held p → N.uses p n → Q n → N.uses p n' → Q n') ∧      -- all notes of the quarrel together
  (∀ j, h ≤ j → j ≤ k → (∀ n, Q n → (s.rcd j).ver n = (s.rcd h).ver n) ∧
      ∀ p, Touches Q p → ((s.rcd j).held p ↔ (s.rcd h).held p)) ∧             -- unchanged since h
  (∀ p, Touches Q p → (held' p ↔ (s.rcd k).held p)) ∧                         -- and nothing new now
  s.clock (h + N.lag) + N.W ≤ T ∧                                             -- a week by the times in the records
  ∀ j, h ≤ j → j ≤ k → ∀ p, Touches Q p → N.bars h p → N.bars j p              -- and who was barred is so still

/-- S2: may a payment that stands in a report of epoch `k + 1` be held? `fit` is asked of the record that gives the chance, never again of a later one. Only if its slip is good and it could have a count from that epoch. -/
def Chance (s : State N) (k : Nat) (p : N.Pay) : Prop :=
  N.sound p ∧ k + 1 ≤ N.last p ∧ ((Permits (s.rcd k) p ∧ N.fit k p) ∨ ∃ i, k = i + 1 ∧ Permits (s.rcd i) p ∧ N.fit i p)

/-- Record `j` shows a quarrel with a note of `p`. -/
def Quarrelled (s : State N) (j : Nat) (p : N.Pay) : Prop := ∃ n, N.uses p n ∧ Tied (s.rcd j) j n

/-- S2, S3, S4: `r` with time `T`, made at true time `F`, is a correct record after record `k`.
Which reports go in, which counts are shown and which quarrels are freed is chosen freely (by a crook, if he makes the block). -/
def Made (s : State N) (k : Nat) (r : Rec N) (T F : Nat) : Prop :=
  ∃ (inc : N.Member → Prop) (cont : N.Member → N.Pay → Prop) (tm rl : N.Member → Nat)
    (shown : N.Pay → Prop) (Q : N.Note → Prop) (held' : N.Pay → Prop),
    (∀ m, inc m → s.report (k + 1) m (cont m) (tm m) (rl m) ∧ rl m ≤ F) ∧      -- the reports counted; a report is signed before it is counted
    Quorum (N.L (k + 1)) inc ∧
    wt (N.L (k + 1)) inc ≤ 2 * wt (N.L (k + 1)) (fun m => inc m ∧ tm m ≤ T) ∧  -- T is the weighted middle of the report times
    (wt (N.L (k + 1)) inc ≤ 2 * wt (N.L (k + 1)) (fun m => inc m ∧ T ≤ tm m) ∨ T = s.clock k) ∧  -- (or the time of the record before, if that is later)
    (∀ p, shown p → ∃ e, e ≤ k + 1 ∧ FinalIn s e p) ∧                          -- only real counts, of epochs up to this one
    -- A4 with P4: an honest keeper puts the count into a block once a record from its epoch on shows a quarrel with the payment;
    -- it is in every record made more than S after that and after he got it
    (∀ p e a, s.kept p e a → a + N.S < F → (∃ j, e ≤ j ∧ j ≤ k ∧ Quarrelled s j p ∧ s.made j + N.S < F) → shown p) ∧
    (∀ p, r.spent p ↔ (s.rcd k).spent p ∨ (shown p ∧ Matches (s.rcd k) p)) ∧
    (∀ p, held' p ↔ ((s.rcd k).held p ∨ (Chance s k p ∧ ∃ m, inc m ∧ cont m p)) ∧ Matches (s.rcd k) p ∧ ¬ r.spent p ∧
        ∀ q, r.spent q → ¬ Rival q p) ∧                                        -- S3: beaten payments are struck
    (∀ p, r.held p ↔ held' p ∧ ¬ Touches Q p) ∧
    (∀ n, (Q n → r.ver n = (s.rcd k).ver n + 1) ∧ (¬ Q n → r.ver n = (s.rcd k).ver n)) ∧
    (∀ p, Touches Q p → ¬ r.spent p) ∧
    ((∀ n, ¬ Q n) ∨ ∃ h, FreeOK s h k T Q held')

open Classical

/-- Member `m` goes on to his next epoch. -/
noncomputable def bump (s : State N) (m m' : N.Member) : Nat := if m' = m then s.cur m + 1 else s.cur m'

/-- Every possible step. Honest members, payees and records keep the rules; crooked members do as they like. -/
inductive Step : State N → State N → Prop
  /-- Time passes. -/
  | tick (s : State N) (t) : s.now ≤ t → Step s { s with now := t }
  /-- An honest member signs a vote that echoes `p` in his running epoch (M1, M2, M5). The first echo and every later fresh vote are the same step. -/
  | vote (s : State N) (m p t) :
      ¬ N.bad m → N.sound p → s.cur m ≤ N.last p → Near t s.now N.c →
      (∀ q, Voted s (s.cur m) m q → ¬ Rival q p) →                                               -- M1
      (∀ q e, s.cur m = e + 1 → Voted s e m q → Rival q p → e ≤ s.closed ∧ Permits (s.rcd e) p) → -- M2
      (∀ n, N.uses p n → N.born n ∨ ∃ q, N.outs q n ∧ (Final s q ∨ ∃ j, j ≤ s.closed ∧ (s.rcd j).spent q)) → -- M5
      Step s { s with vote := fun e' m' p' t' => s.vote e' m' p' t' ∨ (e' = s.cur m ∧ m' = m ∧ p' = p ∧ t' = t) }
  /-- An honest member reports on his running epoch, which needs the record before it, and opens the next (S1, M3). -/
  | report (s : State N) (m t) :
      ¬ N.bad m → s.cur m ≤ s.closed + 1 → Near t s.now N.c →
      Step s { s with
        report := fun e' m' c' t' r' => s.report e' m' c' t' r' ∨
          (e' = s.cur m ∧ m' = m ∧ c' = (fun p => Voted s (s.cur m) m p) ∧ t' = t ∧ r' = s.now)
        cur := bump s m }
  /-- An honest member that was away goes on without a report, but only past epochs whose record is made (S1). -/
  | skip (s : State N) (m) : ¬ N.bad m → s.cur m ≤ s.closed → Step s { s with cur := bump s m }
  /-- A crooked member signs any vote, for any epoch, with any time. -/
  | badVote (s : State N) (m e p t) : N.bad m →
      Step s { s with vote := fun e' m' p' t' => s.vote e' m' p' t' ∨ (e' = e ∧ m' = m ∧ p' = p ∧ t' = t) }
  /-- A crooked member signs any report. He may sign several. -/
  | badReport (s : State N) (m e c t) : N.bad m →
      Step s { s with report := fun e' m' c' t' r' => s.report e' m' c' t' r' ∨
        (e' = e ∧ m' = m ∧ c' = c ∧ t' = t ∧ r' = s.now) }
  /-- The next record is written into a block. -/
  | close (s : State N) (r T) : Made s s.closed r T s.now →
      Step s { s with
        closed := s.closed + 1
        rcd := fun j => if j = s.closed + 1 then r else s.rcd j
        made := fun j => if j = s.closed + 1 then s.now else s.made j
        clock := fun j => if j = s.closed + 1 then T else s.clock j }
  /-- A payee whose clock says `u` takes a count; every vote in it is at most a day from his clock (P3). -/
  | accept (s : State N) (p e u) : Near u s.now N.c →
      Count s (fun m => ∃ t, s.vote e m p t ∧ Near t u N.D) e p →
      Step s { s with accepted := fun p' e' a' => s.accepted p' e' a' ∨ (p' = p ∧ e' = e ∧ a' = s.now) }
  /-- An honest member stores a valid count that somebody handed to him (or a wallet its own). He asks nothing about its age. -/
  | keep (s : State N) (p e) : FinalIn s e p → Step s { s with kept := fun p' e' a' => s.kept p' e' a' ∨ (p' = p ∧ e' = e ∧ a' = s.now) }

/-- The beginning. -/
def start (N : Net) : State N :=
  { now := 0, vote := fun _ _ _ _ => False, report := fun _ _ _ _ _ => False, cur := fun _ => 1, closed := 0,
    rcd := fun _ => Rec.empty N, made := fun _ => 0, clock := fun _ => 0, accepted := fun _ _ _ => False,
    kept := fun _ _ _ => False }

inductive Steps : State N → State N → Prop
  | refl (s) : Steps s s
  | step {a b c} : Steps a b → Step b c → Steps a c

/-- Every state that can come about, in any order of events. -/
def Reach (s : State N) : Prop := Steps (start N) s

/-- What a member can be PROVED to have done, from his own signatures and the public records:
G1 two votes of one epoch echo rivals; G2 votes of two epochs in a row echo rivals and the record between them does not
permit the second; G3 his report leaves out a payment that he echoed in that epoch. -/
def Guilty (s : State N) (m : N.Member) : Prop :=
  (∃ e x y, Voted s e m x ∧ Voted s e m y ∧ Rival x y) ∨
  (∃ e x y, Voted s e m x ∧ Voted s (e + 1) m y ∧ Rival x y ∧ ¬ (e ≤ s.closed ∧ Permits (s.rcd e) y)) ∨
  (∃ e c t r x, s.report e m c t r ∧ Voted s e m x ∧ ¬ c x)

/-- The same, but with evidence that can be laid on the table today: in G2 the record between the two votes is there. -/
def Shown (s : State N) (m : N.Member) : Prop :=
  (∃ e x y, Voted s e m x ∧ Voted s e m y ∧ Rival x y) ∨
  (∃ e x y, Voted s e m x ∧ Voted s (e + 1) m y ∧ Rival x y ∧ e ≤ s.closed ∧ ¬ Permits (s.rcd e) y) ∨
  (∃ e c t r x, s.report e m c t r ∧ Voted s e m x ∧ ¬ c x)

/-- A1: in every member list the crooked hold less than a third of the bonds. -/
def A1 (N : Net) : Prop := ∀ e, 3 * wt (N.L e) N.bad < total (N.L e)

end Vote
