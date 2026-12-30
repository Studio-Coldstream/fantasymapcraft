# Refuse control characters in new names

Engine command admission shares one name check with tools: Unicode Cc and bidi controls are refused with their category and code point, before trimming. Layer, group, object, river, route, realm and scatter commands use it. Labels and titles keep their text policies. Doc continues loading legacy names unchanged.

Refusals name the code point (tests guard it), and the schemas agents read say what is refused. Regression cases cover command refusal without document mutation, ordinary Unicode names, and legacy loading; hostile sweeps include control-bearing names. R5 V3a, V2a and LI2 hardened; no roadmap checkbox changes.
