# derive: a symbol's pattern-grey notice only where the symbol is drawn (#553)
`fantasymapcraft-derive` (#553): a placed symbol outside the region being built no longer reports `PatternGrey`; its paints are made only after the bounds check passes.
