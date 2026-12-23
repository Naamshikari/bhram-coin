import VoteProof
/-! Prints on which axioms each result rests. Only Lean's own three may appear: propext, Classical.choice, Quot.sound.
A hidden gap would show as `sorryAx`. -/
#print axioms Vote.two_final_proves_guilt
#print axioms Vote.no_framing
#print axioms Vote.no_double_payment
#print axioms Vote.final_stays
#print axioms Vote.spent_for_ever
#print axioms Vote.week_is_safe
#print axioms Vote.week_is_safe_by_pace
#print axioms Vote.one_note_one_payee
#print axioms Vote.no_payment_from_nothing
#print axioms Vote.s6_alone_is_not_enough
#print axioms Vote.paper_week_can_rob
