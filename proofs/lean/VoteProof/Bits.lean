/-! One bit for each place in a stream (docs/TRAFFIC.md, crates/bhram-vote/src/bits.rs at b38467a). -/

namespace Vote.Bits

variable {Id : Type}

/-- What a vote says about one stream: the payments whose bit is 0. `n` counts the places from the first one named. -/
def read : List Id → (Nat → Bool) → List Id
  | [], _ => []
  | p :: s, bit => if bit 0 then read s fun i => bit (i + 1) else p :: read s fun i => bit (i + 1)

/-- The bits an honest member sets: 1 for what he has not echoed. -/
def bitsOf (stream : List Id) (echoed : Id → Bool) : Nat → Bool := fun i => (stream[i]?).any fun p => !echoed p

/-- **Nothing is ever full, and nothing is lost:** for every stream, however long and whatever crooks put into it, and every set of echoes there are bits that
say exactly this set. -/
theorem bits_say_all (echoed : Id → Bool) (stream : List Id) : read stream (bitsOf stream echoed) = stream.filter echoed := by
  induction stream with
  | nil => rfl
  | cons p s ih =>
    have e : (fun i => bitsOf (p :: s) echoed (i + 1)) = bitsOf s echoed := by funext i; simp [bitsOf]
    simp only [read, e, ih, List.filter]
    cases h : echoed p <;> simp [bitsOf, h]

/-- More echoes only turn ones into zeros, so a later vote never takes one back. -/
theorem bits_only_fall {a b : Id → Bool} (h : ∀ p, a p = true → b p = true) (s : List Id) (i : Nat) (hb : bitsOf s b i = true) : bitsOf s a i = true := by
  simp only [bitsOf, Option.any_eq_true_iff_get, Option.any] at *
  cases e : s[i]? with
  | none => simp [e] at hb
  | some p =>
    simp only [e] at hb ⊢
    cases ha : a p with
    | false => rfl
    | true => rw [h p ha] at hb; exact hb

/-! ### But a message can be too long

Bits travel as runs of ones, 8 bytes each. A place is packet * 256 + position, so a packet with one payment leaves a gap of 255 places. -/

/-- Number of runs in an ascending list of places (`runs` in bits.rs). -/
def runs : List Nat → Nat
  | [] => 0
  | [_] => 1
  | a :: b :: l => (if a + 1 = b then 0 else 1) + runs (b :: l)

/-- `n` packets with one payment each that nobody can echo: `n` runs. -/
theorem lonely_packets (n k : Nat) : runs ((List.range' k n).map (· * 256)) = n := by
  induction n generalizing k with
  | zero => rfl
  | succ n ih =>
    cases n with
    | zero => rfl
    | succ n =>
      have := ih (k + 1)
      simp only [List.range'_succ, List.map_cons, runs] at this ⊢
      rw [this, if_neg (by omega)]; omega

/-- **Three crooked packers are enough** to make every honest whole vote longer than a vote may be: `VoteMsg::MAX_BYTES` is 20,000 heads of 100 bytes,
16 bytes for each place of one stream, and the signed vote (less than 100,000 bytes); each of the three fills his stream of 1,048,576 with single payments. -/
theorem three_packers_fill_a_vote : 20000 * 100 + 16 * 1048576 + 100000 < 3 * (8 * runs ((List.range' 0 1048576).map (· * 256))) := by
  rw [lonely_packets]; decide


/-! ### After the repair (c79cb68): how long can a vote get, and how many packets does an honest packer need?

A chunk covers 8 packets and costs at most 261 bytes. 200 streams (two lists of 100). -/

/-- Bytes of all bits of a whole vote when a stream may have `limit` packets. -/
def longest (limit : Nat) : Nat := 200 * ((limit + 7) / 8 * 261)

example : longest 30000 = 195750000 := by decide
example : longest 4096 = 26726400 := by decide
example : longest 3000 = 19575000 := by decide

/-- Packets for what came between one vote and the next, 256 payments in each at most. -/
def packetsFor : List Nat → Nat
  | [] => 0
  | n :: l => (n + 255) / 256 + packetsFor l

/-- **An honest packer who packs once per vote** needs at most one packet per vote, and one more for every 256 payments. -/
theorem packets_enough (l : List Nat) : packetsFor l ≤ l.length + l.sum / 256 := by
  induction l with
  | nil => simp [packetsFor]
  | cons n l ih =>
    simp only [packetsFor, List.length_cons, List.sum_cons]
    omega

/-- If never more than 256 payments come between two votes, one packet per vote is enough: 3,000 in ten minutes at five votes a second. -/
theorem one_packet_per_vote {l : List Nat} (h : ∀ n, n ∈ l → n ≤ 256) : packetsFor l ≤ l.length := by
  induction l with
  | nil => simp [packetsFor]
  | cons n l ih =>
    have h1 := h n (List.mem_cons_self)
    have h2 := ih fun m hm => h m (List.mem_cons_of_mem _ hm)
    simp only [packetsFor, List.length_cons]
    omega

end Vote.Bits
