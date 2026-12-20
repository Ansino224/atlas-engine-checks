# Tier 4: runtime

The application loop and the pieces that tie the lower tiers into a running program: fixed-rate simulation next to a variable-rate frame, the extract step that copies what rendering needs out of the simulation, and the pipelined mode that runs the two on different threads. It depends on every tier below and nothing depends on it except tools, packages and examples.
