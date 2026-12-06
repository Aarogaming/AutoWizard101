# Module registry

The data service holds the master registry. Each module owns its own registry, and those stack
into it. Code: `crates/maelstrom-core/src/data_service/registry.rs`.

## A module's registry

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

- `provides`: capabilities offered, with the data topics each needs.
- `calls`: capabilities this module asks other modules for.

Add the registry to the crate's stack (`maelstrom-w101/src/module_registries.rs`).

## The master registry

- `register_modules` is all or nothing. A blank entry, a repeated module or a second provider of
  one capability refuses the whole stack.
- `unregister_module` frees its capabilities, so another module can take them.
- The `Actions` domain's `registered_capabilities` comes only from this registry.
- `modules().unresolved_calls()` lists calls nothing provides.
- `MaelstromDataServer::subscribe_capability` resolves a capability and subscribes the caller to
  that call's topics. The caller does not name the providing module.

An entry is a statement by its module. It grants no authority and proves no behaviour.

## Accountability

`cargo test -p maelstrom-core --test module_accountability` fails when a module under
`crates/*/src` has no `REGISTRY` and is not in
`crates/maelstrom-core/tests/unregistered_modules.txt`, when a listed module is now registered,
or when a W101 registry is missing from the stack. Do not add lines to that list.

The commit hook runs affected tests only, so a new module in another crate may be caught only by
a full run (`cargo xtask gate --head --full`) or CI.

## Not done

- Most modules are still in the unregistered list.
- Resolution finds a provider and its data feed. It does not invoke the module: orchestrators are
  still constructed and stepped directly by their callers.
- The data server loads the W101 stack only in `new_w101_default` (`w101-builtin` feature).
- Input and output names are free text.
- Nothing checks that a module reads only the topics it lists.
- `MaelstromNavigation` and files outside `crates/*/src` are not scanned.
