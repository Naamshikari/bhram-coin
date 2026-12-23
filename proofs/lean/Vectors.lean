import VoteProof.Exec
/-! Prints the test vectors for crates/bhram-vote: `lake env lean --run Vectors.lean > ../../crates/bhram-vote/vectors/lean.txt`.
Every state in them is a state of the proved model (`play_sound`). The format stands in the head of the output. -/

open Vote.Exec

structure Gen where
  C : Cfg
  x : XS := begin_
  seed : Nat
  out : Array String := #[]
  faults : Nat := 0
  freed : Nat := 0

abbrev G := StateM Gen

def rnd (n : Nat) : G Nat := do
  let s := ((← get).seed * 6364136223846793005 + 1442695040888963407) % 2 ^ 64
  modify fun g => { g with seed := s }
  return (s / 2 ^ 33) % n
def say (l : String) : G Unit := modify fun g => { g with out := g.out.push l }
def commas (l : List Nat) : String := if l.isEmpty then "-" else ",".intercalate (l.map toString)
def sorted (l : List Nat) : List Nat := ((uniq l).toArray.qsort (· < ·)).toList

def ask (p e : Nat) : G Unit := do
  let g ← get
  let j := judge g.C g.x e p
  say s!"final {p} {e} {if j == 1 then "c1" else if j == 3 then "c3" else "none"}"
def askAll : G Unit := do
  let g ← get
  for p in List.range g.C.pays.length do
    for e in [g.x.closed, g.x.closed + 1, g.x.closed + 2] do
      if e > 0 then ask p e

/-- Carries an event out in the model and writes it down. -/
def act (ev : Ev) : G Bool := do
  let g ← get
  match do_ g.C g.x ev, ev with
  | none, .echo m p => say s!"echo {m} {p} no"; return false
  | none, .close inc shown =>
    let d := draft g.C g.x inc shown
    say s!"# NOT MADE {inc} {shown} T {d.T} spent {d.spent} held {d.held} Q {d.Q}"; return false
  | none, _ => return false
  | some y, ev =>
    modify fun g => { g with x := y }
    match ev with
    | .tick _ => pure ()
    | .echo m p => say s!"echo {m} {p} yes"; ask p (g.x.cur m)
    | .forge m e p => say s!"forge {m} {e} {p}"
    | .skip m => if y.cur m == y.closed + 1 then say s!"miss {m} {y.cur m}"
    | .report m => say s!"report {m} {g.x.now} {commas (sorted (echoed g.x (g.x.cur m) m))}"
    | .lie m e t ps => say s!"lie {m} {e} {t} {commas (sorted ps)}"
    | .close inc shown => do
      say s!"close {commas inc} {if shown.isEmpty then "-" else ",".intercalate (shown.map fun s => s!"{s.1}@{s.2}")}"
      let r := y.recs y.closed
      say s!"record {y.closed} {y.clock y.closed}"
      for n in List.range g.C.notes do
        let v := r.vers.getD n 0
        if v > (g.x.recs g.x.closed).vers.getD n 0 then modify fun g => { g with freed := g.freed + 1 }
        let by_ := r.spent.filter fun p => g.C.usesB p n && g.C.verOf p n == v
        let on := sorted ((r.held.filter fun q => q.2 == n).map (·.1))
        say s!"mark {n} {v} {if by_.isEmpty then (if on.isEmpty then "none" else "held:" ++ commas on) else "spent:" ++ commas by_}"
      askAll
    return true

/-- An honest member's turn: he reports, or, if his epoch was closed without him, goes to the newest one. -/
partial def turn (m : Nat) : G Unit := do
  let x := (← get).x
  if x.cur m ≤ x.closed then
    if ← act (.skip m) then
      if (← get).x.cur m ≤ x.closed then turn m
  else let _ ← act (.report m)

def head (name : String) (day : Nat) : G Unit := do
  let C := (← get).C
  say s!"run {name}"
  say s!"times {day} {C.week} {C.weekRecords}"
  for (m, w) in C.mem do say s!"member {m} {w}"
  let mut i := 0
  for (l, s) in C.pays do
    say s!"pay {i} {l} {",".intercalate (s.map fun a => s!"{a.1}:{a.2}")}"
    i := i + 1

def tickBy (d : Nat) : G Unit := do let _ ← act (.tick ((← get).x.now + d))
def all_ (l : List Ev) : G Unit := do
  for e in l do
    match e with
    | .report m => turn m
    | e => let _ ← act e

/-- Reports of these members and the record from them. -/
def round (ms : List Nat) (shown : List (Nat × Nat)) (d : Nat := 10) : G Unit := do
  tickBy d
  for m in ms do
    if (← get).x.cur m ≤ (← get).x.closed then turn m
    turn m
  if !(← act (.close ms shown)) then modify fun g => { g with faults := g.faults + 1 }

/-- Reports without rivals in them (the crate refuses others as a whole). -/
def clean (C : Cfg) (l : List Nat) : List Nat := l.foldl (fun r p => if r.any (rivalB C p) then r else r ++ [p]) []

def randomStep : G Unit := do
  let g ← get
  let C := g.C; let x := g.x
  let nm := C.mem.length
  let m ← rnd nm
  let p := min (← rnd C.pays.length) (← rnd C.pays.length)
  let k := x.closed
  match ← rnd 12 with
  | 0 => tickBy (← rnd 90)
  | 1 | 2 | 3 | 4 | 5 =>
    if C.bad.contains m then
      let e := k + (← rnd 3)
      if e > 0 && !votedB x e m p then let _ ← act (.forge m e p)
    else if !votedB x (x.cur m) m p then let _ ← act (.echo m p)
  | 6 | 7 | 8 =>
    if C.bad.contains m then
      if (reportOf x (k + 1) m).isNone then
        let mut ps := []
        for q in List.range C.pays.length do if (← rnd 2) == 0 then ps := ps ++ [q]
        let t := x.now + (← rnd 100)
        let _ ← act (.lie m (k + 1) (t - min t (← rnd 100)) (clean C ps))
    else turn m
  | _ =>
    let mut inc := []
    for q in List.range nm do
      if (reportOf x (k + 1) q).isSome && (← rnd 9) != 0 then inc := inc ++ [q]
    if quorumB C inc.contains then
      let mut shown := []
      for q in List.range C.pays.length do
        for e in [k, k + 1] do
          if e > 0 && judge C x e q != 0 && !(x.recs k).spent.contains q && matchesB C (x.recs k) q && !(shown.any fun s : Nat × Nat => s.1 == q) && (← rnd 3) == 0 then
            shown := shown ++ [(q, e)]
      if !(← act (.close inc shown)) then modify fun g => { g with faults := g.faults + 1 }

def four : List (Nat × Nat) := [(0, 1), (1, 1), (2, 1), (3, 1)]
def cfg (mem : List (Nat × Nat)) (bad : List Nat) (pays : List (Nat × List (Nat × Nat))) (notes wr : Nat) : Cfg := ⟨mem, bad, pays, notes, 168, wr⟩

def fixed : List (String × Cfg × G Unit) := [
  ("plain", cfg four [3] [(9, [(0, 0)]), (9, [(1, 0)])] 2 1, do
    all_ [.echo 0 0, .echo 1 0, .echo 2 0]; round [0, 1, 2] []; all_ [.echo 0 1, .report 0, .echo 0 1, .echo 1 1, .echo 2 1]; all_ [.lie 3 2 5 [0]]; tickBy 10; all_ [.report 1, .report 2, .close [1, 2, 3] []]; round [0, 1, 2] []),
  ("two-lists-c3", cfg four [3] [(9, [(0, 0)])] 1 1, do
    all_ [.report 0, .report 1, .echo 0 0, .echo 1 0, .report 2, .echo 2 0]; askAll; round [0, 1, 2] []),
  ("signed-twice-freed-paid-again", cfg four [3] [(9, [(0, 0)]), (9, [(0, 0)]), (20, [(0, 1)])] 1 1, do
    all_ [.echo 0 0, .echo 1 1, .echo 2 0]; for _ in List.range 3 do round [0, 1, 2] [] 40
    round [0, 1, 2] [] 100; all_ [.echo 0 2]; round [0, 1, 2] [] 68; all_ [.echo 0 2, .echo 1 2, .echo 2 2, .echo 0 0]; round [0, 1, 2] []),
  ("shown-within-the-week", cfg four [3] [(9, [(0, 0)]), (9, [(0, 0)])] 1 1, do
    all_ [.echo 0 0, .echo 1 1, .echo 2 0, .forge 3 1 0]; round [0, 1, 2] []; round [0, 1, 2] [] 40; round [0, 1, 2] [(0, 1)] 40),
  -- a third payment joins the quarrel one record later: the week of the others does not begin again (Q2)
  ("new-payment-moves-no-week", cfg four [3] [(20, [(0, 0), (1, 0)]), (20, [(0, 0)]), (20, [(1, 0)])] 2 1, do
    all_ [.echo 0 0, .echo 1 1]; round [0, 1, 2] []; all_ [.lie 3 2 15 [2]]; round [0, 1, 2, 3] []; round [0, 1, 2] []; round [0, 1, 2] [] 100; round [0, 1, 2] [] 70; round [0, 1, 2] [] 10),
  ("ran-out-freed", cfg four [3] [(2, [(0, 0), (1, 0)]), (20, [(1, 1)])] 2 2, do
    all_ [.echo 0 0]; for _ in List.range 5 do round [0, 1, 2] [] 60
    all_ [.echo 0 1]; round [0, 1, 2] [] 60; all_ [.echo 0 1, .echo 1 1, .echo 2 1]; round [0, 1, 2] []),
  -- z on note b beats x on a and b. Member 0 echoed x in epoch 1 and stands in epoch 2 when record 2 strikes x:
  -- he must still refuse y on a, or he is guilty by G2.
  ("record-e-not-the-newest", cfg four [3] [(9, [(0, 0), (1, 0)]), (9, [(0, 0)]), (9, [(1, 0)])] 2 1, do
    all_ [.echo 0 0, .echo 1 2, .echo 2 2, .forge 3 1 2, .report 0, .report 1, .report 2]
    all_ [.close [0, 1, 2] [], .report 1, .report 2, .lie 3 2 0 []]
    all_ [.close [1, 2, 3] [(2, 1)], .echo 0 1, .echo 1 1]
    all_ [.report 0]; round [0, 1, 2] []; all_ [.echo 0 1]; round [0, 1, 2] []),
  ("time-never-runs-back", cfg [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)] [5, 6] [(9, [(0, 0)])] 1 1, do
    tickBy 100; round [0, 1, 2, 3, 4] []; all_ [.report 0, .report 1, .report 2, .lie 5 2 0 [], .lie 6 2 3 [0], .close [0, 1, 2, 5, 6] []]),
  ("rival-in-hidden-votes", cfg four [3] [(9, [(0, 0)]), (9, [(0, 0)])] 1 1, do
    all_ [.echo 0 0, .echo 1 0, .forge 3 1 0, .forge 3 1 1, .echo 2 1, .report 0, .report 2, .report 1, .lie 3 1 9 [1], .close [0, 2, 3] [],
      .echo 0 1, .echo 1 1, .forge 3 2 1, .echo 2 1]; round [0, 1, 2] [(0, 1)])]

def crews : List (List (Nat × Nat) × List Nat) := [
  (four, [3]), (four, []), ([(0, 2), (1, 1), (2, 1), (3, 1)], [2]), ([(0, 3), (1, 2), (2, 2), (3, 1), (4, 3)], [4]),
  ([(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)], [5, 6]), ([(0, 100), (1, 100), (2, 7), (3, 100), (4, 90)], [4, 2])]

def randomCfg : G Cfg := do
  let (mem, bad) := crews[← rnd crews.length]!
  let notes := 1 + (← rnd 3)
  let mut pays := []
  for _ in List.range (2 + (← rnd 4)) do
    let mut s : List (Nat × Nat) := []
    for n in List.range notes do 
      let v := (← rnd 4) / 3
      if (← rnd 2) == 0 then s := s ++ [(n, v)]
    if s.isEmpty then s := [(← rnd notes, 0)]
    let short ← rnd 12
    pays := pays ++ [(if short < 4 then 1 + short else 1000, s)]
  return ⟨mem, bad, pays, notes, 20 + (← rnd 100), 1 + (← rnd 3)⟩

def main (args : List String) : IO UInt32 := do
  let runs := ((args[0]?).bind String.toNat?).getD 200
  IO.println "# Made by proofs/lean/Vectors.lean. Do not edit. Every step is a step of the model proved in Lean (Exec.play_sound)."
  IO.println "# run NAME | times DAY WEEK WEEKRECORDS | member M BOND | pay P LAST NOTE:VERSION,... | echo M P yes/no | forge M E P (crooked vote)"
  IO.println "# report M T P,.. | lie M E T P,.. (crooked report) | miss M E (his epoch was closed without him; now he stands in E) | close MEMBERS P@E,.. (counts shown) | record N TIME | mark NOTE VERSION none/spent:P/held:P,.."
  IO.println "# final P E none/c1/c3 | end. `-` is an empty list. The week counts from the time in record h+2, freeing from number h+2+WEEKRECORDS."
  let mut faults := 0; let mut freed := 0; let mut fin := 0; let mut no := 0
  let mut seed := 20261222
  for i in List.range (fixed.length + runs) do
    let g : Gen := match fixed[i]? with
      | some (name, C, w) => ((do head name 24; w; say "end" : G Unit).run { C, seed }).2
      | none =>
        let (C, g) := (randomCfg).run { C := cfg four [] [] 0 1, seed := seed + i }
        ((do head s!"random-{i - fixed.length}" 24; for _ in List.range 110 do randomStep
             askAll; say "end" : G Unit).run { C, seed := g.seed }).2
    for l in g.out do IO.println l
    faults := faults + g.faults; freed := freed + g.freed
    fin := fin + (g.out.filter fun l => l.startsWith "final" && !l.endsWith "none").size
    no := no + (g.out.filter fun l => l.endsWith " no").size
  IO.eprintln s!"{runs + fixed.length} runs, {freed} notes freed, {fin} answers final, {no} echoes refused, {faults} records the program could not make"
  return if faults == 0 then 0 else 1
