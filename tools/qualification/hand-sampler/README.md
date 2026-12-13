# Offline hand supplier and battle comparison

From this directory, run these commands sequentially. Training overwrites frozen.json. Evaluation reads that checkpoint and writes paired.csv. Each process completes its battles before reporting.

    cargo run --locked --offline --release -- train sampler-pack.json
    cargo run --locked --offline --release -- evaluate sampler-pack.json 10000 512

The pack contains the six Twoface opening cards and a recorded Night Orb Satyr. Template and instance IDs are retained for the calibration hand; generated copies get distinct deal-local identities. Colossal is supplied but unavailable in both policies until the sampler models enchanting. Costs are specified by the pack. Power Link and Fire Dragon model three periodic ticks; single actions name a target, while area attacks affect all living enemies. A single Fireblade applies to the next Fire attack. Casting is deterministic. No crit, fizzle, boss cheat, treasure cards, discards, or shadow/school pip costs are modeled. Pip regeneration and enemy attacks are seeded scenario rules.

Profiles declare HP, primary school, damage bonus and a weighted card pool (indices in cards). Enemy pools declare synthetic encounter archetypes and base health, school and damage. This is a compact experimental pack, not a boss database. Extending the catalog requires supported effect semantics and evidence-backed values. Reviewed effect kinds in the bundled pack are 1, 3, 28, 52, 76 and 77. Run comparison on a new seed interval after changing a pack or policy. The 512 published deals are now regression evidence.

Both policies share Maelstrom's Rust round resolver, finite deck and per-turn seed schedule. Divergent actions can consume different numbers of cards. The baseline calls maelstrom_w101::combat_coach::suggest_card each turn. The five candidate weights score recovery, eliminating a threatening enemy, blade setup, periodic damage and passing. The fitter ranks configurations by terminal wins, then remaining health and battle length. Seeded simulated outcomes do not authorize live action.
