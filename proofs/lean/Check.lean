import VoteProof
/-! Prints on which axioms each result rests. Only Lean's own three may appear: propext, Classical.choice, Quot.sound.
A hidden gap would show as `sorryAx`. -/
#print axioms Vote.two_final_proves_guilt
#print axioms Vote.no_framing
#print axioms Vote.s6_complete
#print axioms Vote.s6_just
#print axioms Vote.no_double_payment
#print axioms Vote.final_stays
#print axioms Vote.spent_for_ever
#print axioms Vote.week_is_safe
#print axioms Vote.week_is_safe_by_pace
#print axioms Vote.one_note_one_payee
#print axioms Vote.no_payment_from_nothing
#print axioms Vote.never_frozen
#print axioms Vote.honest_payment_gets_final
#print axioms Vote.s6_alone_is_not_enough
#print axioms Vote.paper_week_can_rob
#print axioms Vote.Pocket.pocket_bound
#print axioms Vote.Pocket.cover_is_enough
#print axioms Vote.Pocket.cover_is_enough_third
#print axioms Vote.Zone.reserve_covers_all
#print axioms Vote.Zone.only_owners_take
#print axioms Vote.Zone.silent_owner_keeps
#print axioms Vote.Zone.data_is_open
#print axioms Vote.Law.supply
#print axioms Vote.Law.nothing_from_nothing
#print axioms Vote.Law.none_within_an_epoch
#print axioms Vote.Law.note_stays
#print axioms Vote.Law.module_stays
#print axioms Vote.Law.day_rate
#print axioms Vote.Law.sunk_is_not_checked
#print axioms Vote.Law.burned_counts_twice
#print axioms Vote.Exec.play_sound
#print axioms Vote.Exec.play_no_double
