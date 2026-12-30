# engine, region: a deep edit reserves each step's boolean and body's union by its bound, refused before it allocates (#271b)

A deep edit's replay now runs every body union and every step boolean capped at what is left of
its reservation (`BooleanBudget::max_bytes`, #271a's bound), so one past it is refused by name
before it allocates instead of being charged after it. `region`'s replay gives each step's boolean
what its operation's cap leaves once what the replay holds before the step is counted, reserves the
bound first (its edge term, then `geom::boolean_bound`) and reports it as the step's working memory
(`Progress::working`); `brush`'s hulls refuse the union's edge term before any polygon under a cap
(`body::union_input` counts it). The engine's reservation (`hold::deep`) now includes the larger of a
step's and a body union's bounds (the union estimated from the chain's overlapping hulls), so
ordinary edits are not refused; commits, previews, looks, the tail worker and exports stay
uncapped. Results are unchanged. Crates: engine, region, brush. Remaining overshoot: the stack
rule's own maps around a step's boolean, the final sharing, and near-collinear stacks (#276).
