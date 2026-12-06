# Module registry

The data service holds the master registry. Every Rust module is in it under one contract,
`ModuleRegistry`. Code: `crates/maelstrom-core/src/data_service/registry.rs`.

## Two kinds of entry

**Declared.** The module owns a `const REGISTRY`:

```rust
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.fishing.session",
        inputs: &["energy", "audio-cue"],
        outputs: &["input-events"],
        subscribes: &[DataTopic::Context, DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};
```

Add it to the crate's stack (`maelstrom-w101/src/module_registries.rs`).

**Discovered.** `maelstrom-platform/build.rs` writes an entry for every other module in
`crates/*/src` and `MaelstromNavigation`. Its one capability is its identity,
`module.<crate>.<path>`. `subscribes` holds the data topics its source names, `calls` the modules
its source refers to. Inputs and outputs are empty: text cannot show them. Discovered identities
are not published as capabilities.

## The master registry

- `register_modules` is all or nothing. A blank entry, a repeated module or a second provider of
  one capability refuses the whole stack.
- `unregister_module` frees its capabilities, so another module can take them.
- The `Actions` domain's `registered_capabilities` lists declared capabilities only.
- `modules().undeclared()` lists modules with only a discovered entry.
- `modules().unresolved_calls()` lists calls nothing provides. The neutral server does not load
  the W101 stack, so calls into W101 are unresolved there.
- `MaelstromDataServer::subscribe_capability` resolves a capability and subscribes the caller to
  that call's topics.

An entry grants no authority and proves no behaviour.

## Calling a capability

A capability becomes callable with a type implementing `Capability` (its id, request and response)
and a `CapabilityProvider` (or `CapabilityProviderMut`, for a provider that advances its state) on
the value that answers it. `MasterRegistry::call` and `call_mut` invoke that value only while its
module is the registered provider, and otherwise return `CallError`. The registry gates a provider
the caller already holds; it does not construct or choose one.

| Capability | Caller | When refused |
|---|---|---|
| `w101.combat.turn-evaluate` | combat session | no turn is decided |
| `w101.combat.turn-execution` | engine and farming loop, in-duel steps | duel abandoned, held button released |
| `w101.fishing.session` | engine | session stopped, held input released |
| `w101.minigame.silver-chest` | engine | session stopped, held key released |
| `w101.economy.craft-and-trade` | engine | not stepped |
| `w101.gardening.session` | engine | not stepped |

Callers start with the W101 stack. `PlatformRuntimeRunner` replaces that with the data service's
master registry, again whenever it changes, and the engine passes it to its subsystems.

## Ratchets

| Check | List that may only shrink |
|---|---|
| `cargo test -p maelstrom-core --test module_accountability`: no `REGISTRY` of its own | `crates/maelstrom-core/tests/unregistered_modules.txt` |
| `cargo test -p maelstrom-platform --lib data_server`: nothing appears to use it | `crates/maelstrom-platform/tests/unused_modules.txt` |

"Unused" means no other module names it by path or names a public item only it defines. Entry
points (`lib`, `main`, binaries) are skipped. Treat a listing as a lead: a module reached only
through exported C symbols, a crate's public re-export or tests is listed too.

## Not done

- Most modules have only a discovered entry.
- Only the calls above are typed. Starting and stopping sessions, out-of-duel combat resets,
  subsystem `step`, pet training, housing and castle magic still call directly.
- Only `PlatformRuntimeRunner` hands over the data service's registry.
- The data server loads the W101 stack only in `new_w101_default` (`w101-builtin` feature).
- Input and output names are free text.
- Nothing checks that a declared module reads only the topics it lists.
