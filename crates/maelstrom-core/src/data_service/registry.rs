//! `data_service::registry`: the data service's master registry of modules.
//!
//! Each module owns a `const REGISTRY: ModuleRegistry` naming the capabilities it provides, the
//! data topics each needs, and the capabilities it calls on others. Those registries stack into
//! the [`MasterRegistry`] held by the data service, so callers ask for a capability and never name
//! a module. Registration fails closed: a faulty or conflicting stack changes nothing. An entry is
//! a statement by its module; it grants no authority and proves no behaviour.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::{DataTopic, DataTopicMask};

/// One capability a module provides.
#[derive(Debug, PartialEq, Eq)]
pub struct CallSpec {
    pub capability: &'static str,
    /// Short names of what the call takes.
    pub inputs: &'static [&'static str],
    /// Short names of what the call returns.
    pub outputs: &'static [&'static str],
    pub subscribes: &'static [DataTopic],
    pub publishes: &'static [DataTopic],
}

impl CallSpec {
    /// The topic filter a subscriber needs to feed this call.
    pub fn subscription(&self) -> DataTopicMask {
        self.subscribes.iter().fold(DataTopicMask::NONE, |mask, t| {
            mask.union(DataTopicMask::from_topic(*t))
        })
    }
}

/// A module's own registry.
#[derive(Debug, PartialEq, Eq)]
pub struct ModuleRegistry {
    /// `module_path!()` of the owning module.
    pub module: &'static str,
    pub provides: &'static [CallSpec],
    /// Capabilities this module asks other modules for.
    pub calls: &'static [&'static str],
}

/// Capability prefix of an entry generated from source for a module without its own registry.
pub const DISCOVERED_PREFIX: &str = "module.";

/// The data service's own entry.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "data.registry",
        inputs: &["module-registries"],
        outputs: &["capability-resolution"],
        subscribes: &[],
        publishes: &[DataTopic::Actions],
    }],
    calls: &[],
};

/// Why a stack of module registries was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// A blank module name or capability, or a module providing nothing and calling nothing.
    Incomplete(String),
    DuplicateModule(String),
    /// One capability has exactly one provider.
    DuplicateCapability(String),
}

/// The provider chosen for a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    pub module: &'static str,
    pub call: &'static CallSpec,
}

/// Every registered module, indexed by module and by capability.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MasterRegistry {
    modules: BTreeMap<&'static str, &'static ModuleRegistry>,
    providers: BTreeMap<&'static str, Resolution>,
}

impl MasterRegistry {
    /// Adds a stack of module registries, all or nothing.
    pub fn register(&mut self, stack: &[&'static ModuleRegistry]) -> Result<(), RegistryError> {
        let mut next = self.clone();
        for entry in stack {
            let blank = entry.module.trim().is_empty()
                || (entry.provides.is_empty() && entry.calls.is_empty())
                || entry
                    .provides
                    .iter()
                    .any(|c| c.capability.trim().is_empty())
                || entry.calls.iter().any(|c| c.trim().is_empty());
            if blank {
                return Err(RegistryError::Incomplete(entry.module.to_string()));
            }
            if next.modules.insert(entry.module, entry).is_some() {
                return Err(RegistryError::DuplicateModule(entry.module.to_string()));
            }
            for call in entry.provides {
                let found = Resolution {
                    module: entry.module,
                    call,
                };
                if next.providers.insert(call.capability, found).is_some() {
                    return Err(RegistryError::DuplicateCapability(
                        call.capability.to_string(),
                    ));
                }
            }
        }
        *self = next;
        Ok(())
    }

    /// Removes a module and what it provides, so another may take its capabilities.
    pub fn unregister(&mut self, module: &str) -> bool {
        if self.modules.remove(module).is_none() {
            return false;
        }
        self.providers.retain(|_, found| found.module != module);
        true
    }

    /// The provider of a capability, if one is registered.
    pub fn resolve(&self, capability: &str) -> Option<Resolution> {
        self.providers.get(capability).copied()
    }

    /// A module's own registry.
    pub fn module(&self, name: &str) -> Option<&'static ModuleRegistry> {
        self.modules.get(name).copied()
    }

    /// Number of registered modules.
    pub fn len(&self) -> usize {
        self.modules.len()
    }

    /// True when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Every declared capability, sorted. Discovered identities are not capabilities to publish.
    pub fn capabilities(&self) -> Vec<String> {
        self.providers
            .keys()
            .filter(|c| !c.starts_with(DISCOVERED_PREFIX))
            .map(|c| c.to_string())
            .collect()
    }

    /// Registered modules that have only a discovered identity: no declaration of their own.
    pub fn undeclared(&self) -> Vec<&'static str> {
        self.modules
            .values()
            .filter(|m| {
                m.provides
                    .iter()
                    .all(|c| c.capability.starts_with(DISCOVERED_PREFIX))
            })
            .map(|m| m.module)
            .collect()
    }

    /// `(caller, capability)` pairs that no registered module provides.
    pub fn unresolved_calls(&self) -> Vec<(&'static str, &'static str)> {
        let mut missing = BTreeSet::new();
        for entry in self.modules.values() {
            for call in entry.calls {
                if !self.providers.contains_key(call) {
                    missing.insert((entry.module, *call));
                }
            }
        }
        missing.into_iter().collect()
    }
}

/// The typed contract of one capability: what a caller passes and gets back.
pub trait Capability {
    const ID: &'static str;
    type Request<'a>;
    type Response;
}

/// A value that answers a capability on behalf of the module whose registry declares it.
pub trait CapabilityProvider<C: Capability> {
    const REGISTRY: &'static ModuleRegistry;
    fn invoke(&self, request: C::Request<'_>) -> C::Response;
}

/// A [`CapabilityProvider`] whose answer advances its own state.
pub trait CapabilityProviderMut<C: Capability> {
    const REGISTRY: &'static ModuleRegistry;
    fn invoke_mut(&mut self, request: C::Request<'_>) -> C::Response;
}

/// Why a capability call was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallError {
    /// No registered module provides the capability.
    Unprovided(&'static str),
    /// The registered provider is a different module from the one offered.
    OtherProvider {
        capability: &'static str,
        registered: &'static str,
    },
}

impl MasterRegistry {
    /// Calls `provider` only while its module is the registered provider of `C`.
    pub fn call<C: Capability, P: CapabilityProvider<C>>(
        &self,
        provider: &P,
        request: C::Request<'_>,
    ) -> Result<C::Response, CallError> {
        self.admit(C::ID, P::REGISTRY.module)?;
        Ok(provider.invoke(request))
    }

    /// [`Self::call`] for a provider that advances its own state.
    pub fn call_mut<C: Capability, P: CapabilityProviderMut<C>>(
        &self,
        provider: &mut P,
        request: C::Request<'_>,
    ) -> Result<C::Response, CallError> {
        self.admit(C::ID, P::REGISTRY.module)?;
        Ok(provider.invoke_mut(request))
    }

    fn admit(&self, capability: &'static str, module: &str) -> Result<(), CallError> {
        let found = self
            .resolve(capability)
            .ok_or(CallError::Unprovided(capability))?;
        if found.module != module {
            return Err(CallError::OtherProvider {
                capability,
                registered: found.module,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_service::{ActionsDomainState, CategorizedDataStore};

    static EYES: ModuleRegistry = ModuleRegistry {
        module: "test::eyes",
        provides: &[CallSpec {
            capability: "test.see",
            inputs: &["frame"],
            outputs: &["facts"],
            subscribes: &[DataTopic::Context, DataTopic::Resources],
            publishes: &[DataTopic::Context],
        }],
        calls: &[],
    };
    static HANDS: ModuleRegistry = ModuleRegistry {
        module: "test::hands",
        provides: &[],
        calls: &["test.see", "test.hear"],
    };
    static RIVAL: ModuleRegistry = ModuleRegistry {
        module: "test::rival",
        provides: EYES.provides,
        calls: &[],
    };
    static HOLLOW: ModuleRegistry = ModuleRegistry {
        module: "test::hollow",
        provides: &[],
        calls: &[],
    };

    #[test]
    fn stacks_resolve_report_missing_calls_and_refuse_conflicts_whole() {
        let mut master = MasterRegistry::default();
        master.register(&[&EYES, &HANDS]).unwrap();
        let seen = master.resolve("test.see").unwrap();
        assert_eq!(seen.module, "test::eyes");
        assert!(seen.call.subscription().contains(DataTopic::Resources));
        assert!(!seen.call.subscription().contains(DataTopic::Intent));
        assert_eq!(master.unresolved_calls(), [("test::hands", "test.hear")]);

        let before = master.clone();
        assert_eq!(
            master.register(&[&REGISTRY, &RIVAL]),
            Err(RegistryError::DuplicateCapability("test.see".into()))
        );
        assert_eq!(
            master.register(&[&EYES]),
            Err(RegistryError::DuplicateModule("test::eyes".into()))
        );
        assert_eq!(
            master.register(&[&HOLLOW]),
            Err(RegistryError::Incomplete("test::hollow".into()))
        );
        assert_eq!(master, before);

        assert!(master.unregister("test::eyes"));
        assert!(master.resolve("test.see").is_none());
        master.register(&[&RIVAL]).unwrap();
        assert_eq!(master.resolve("test.see").unwrap().module, "test::rival");
    }

    struct Echo;
    struct See;
    impl Capability for See {
        const ID: &'static str = "test.see";
        type Request<'a> = &'a str;
        type Response = usize;
    }
    impl CapabilityProvider<See> for Echo {
        const REGISTRY: &'static ModuleRegistry = &EYES;
        fn invoke(&self, request: &str) -> usize {
            request.len()
        }
    }

    #[test]
    fn calls_reach_only_the_registered_provider() {
        let mut master = MasterRegistry::default();
        assert_eq!(
            master.call::<See, _>(&Echo, "abc"),
            Err(CallError::Unprovided("test.see"))
        );
        master.register(&[&EYES]).unwrap();
        assert_eq!(master.call::<See, _>(&Echo, "abc"), Ok(3));
        assert!(master.unregister("test::eyes"));
        master.register(&[&RIVAL]).unwrap();
        assert_eq!(
            master.call::<See, _>(&Echo, "abc"),
            Err(CallError::OtherProvider {
                capability: "test.see",
                registered: "test::rival"
            })
        );
    }

    #[test]
    fn store_publishes_the_master_capability_list_and_keeps_it() {
        let mut store = CategorizedDataStore::new();
        store.register_modules(&[&EYES]).unwrap();
        assert_eq!(store.actions().registered_capabilities, ["test.see"]);
        // A later actions publication cannot drop or invent capabilities.
        store.publish_actions(ActionsDomainState {
            registered_capabilities: alloc::vec!["test.invented".into()],
            ..ActionsDomainState::default()
        });
        assert_eq!(store.actions().registered_capabilities, ["test.see"]);
        assert!(store.unregister_module("test::eyes"));
        assert!(store.actions().registered_capabilities.is_empty());
    }
}
