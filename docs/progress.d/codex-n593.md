# engine: a batch record's held-by-address table is charged to its take (#593)

The engine crate reserves an upper bound on the batch record's held-by-address table in each due open revision or final tail pick, transferring its actual allocation from reserved to held bytes at the take. The table is built directly from borrowed inputs in one allocation, without temporary clones; idle revisions need no take reservation. Completed-take checks include the table within the derived allowance. No roadmap item changed.
