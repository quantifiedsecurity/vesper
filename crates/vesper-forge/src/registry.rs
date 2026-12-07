//! Trusted definition registry: global identity separate from printed names.
//!
//! A [`DefId`] is the resolved identity of a global definition. The printed
//! path and any span are display data only. Untrusted macro output may *claim*
//! a `DefId`; [`DefinitionRegistry::validate_claim`] checks the claim against
//! this host-supplied registry, so a guest cannot invent a definition, claim
//! that a definition belongs to a package, or reach one its package cannot see.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::ForgeError;

/// Version of the serialized [`DefinitionRegistry`].
pub const REGISTRY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackageId(pub u32);

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pkg{}", self.0)
    }
}

/// Package-qualified global definition identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DefId {
    pub package: PackageId,
    pub item: u32,
}

impl fmt::Display for DefId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.package, self.item)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Visibility {
    Public,
    Package,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DefKind {
    Function,
    /// An effect declaration; handlers are constructed for it.
    Effect,
    /// An effect operation (performing it requires the effect's authority).
    EffectOp,
    /// A handler implementation.
    Handler,
    /// A macro definition (its package is the macro package).
    Macro,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageInfo {
    pub id: PackageId,
    pub name: String,
    /// Direct dependencies whose public definitions this package may name.
    pub dependencies: BTreeSet<PackageId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefInfo {
    pub id: DefId,
    /// Printed path, e.g. `@vesper-wire/hash::WireHash::hash_into`.
    pub path: String,
    pub kind: DefKind,
    pub visibility: Visibility,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryWire {
    schema_version: u32,
    packages: Vec<PackageInfo>,
    definitions: Vec<DefInfo>,
}

/// Host-trusted packages and definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RegistryWire", into = "RegistryWire")]
pub struct DefinitionRegistry {
    packages: BTreeMap<PackageId, PackageInfo>,
    definitions: BTreeMap<DefId, DefInfo>,
}

impl TryFrom<RegistryWire> for DefinitionRegistry {
    type Error = ForgeError;
    fn try_from(w: RegistryWire) -> Result<Self, ForgeError> {
        #[cfg(vesper_port)]
        crate::port::check_schema(
            "definition registry",
            w.schema_version,
            REGISTRY_SCHEMA_VERSION,
        )?;
        #[cfg(not(vesper_port))]
        if w.schema_version != REGISTRY_SCHEMA_VERSION {
            return Err(ForgeError::Schema {
                what: "definition registry",
                found: w.schema_version,
                expected: REGISTRY_SCHEMA_VERSION,
            });
        }
        let mut r = Self::default();
        for p in w.packages {
            r.add_package(p)?;
        }
        for d in w.definitions {
            r.add_definition(d)?;
        }
        Ok(r)
    }
}

impl From<DefinitionRegistry> for RegistryWire {
    fn from(r: DefinitionRegistry) -> Self {
        Self {
            schema_version: REGISTRY_SCHEMA_VERSION,
            packages: r.packages.into_values().collect(),
            definitions: r.definitions.into_values().collect(),
        }
    }
}

impl DefinitionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_package(&mut self, info: PackageInfo) -> Result<(), ForgeError> {
        #[cfg(vesper_port)]
        crate::port::registry_check_add_package(info.id, self.packages.contains_key(&info.id))?;
        #[cfg(not(vesper_port))]
        self.check_add_package_rust(info.id)?;
        self.packages.insert(info.id, info);
        Ok(())
    }

    #[cfg(any(test, not(vesper_port)))]
    fn check_add_package_rust(&self, id: PackageId) -> Result<(), ForgeError> {
        if self.packages.contains_key(&id) {
            return Err(ForgeError::DuplicateEntry {
                what: "package",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    pub fn add_definition(&mut self, info: DefInfo) -> Result<(), ForgeError> {
        #[cfg(vesper_port)]
        crate::port::registry_check_add_definition(
            info.id,
            self.packages.contains_key(&info.id.package),
            self.definitions.contains_key(&info.id),
        )?;
        #[cfg(not(vesper_port))]
        self.check_add_definition_rust(info.id)?;
        self.definitions.insert(info.id, info);
        Ok(())
    }

    #[cfg(any(test, not(vesper_port)))]
    fn check_add_definition_rust(&self, id: DefId) -> Result<(), ForgeError> {
        if !self.packages.contains_key(&id.package) {
            return Err(ForgeError::UnknownPackage(id.package));
        }
        if self.definitions.contains_key(&id) {
            return Err(ForgeError::DuplicateEntry {
                what: "definition",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    /// Every package, in id order.
    #[cfg_attr(not(vesper_port), allow(dead_code))]
    pub(crate) fn packages(&self) -> impl Iterator<Item = &PackageInfo> {
        self.packages.values()
    }

    pub fn package(&self, id: PackageId) -> Option<&PackageInfo> {
        self.packages.get(&id)
    }

    pub fn definition(&self, id: DefId) -> Option<&DefInfo> {
        self.definitions.get(&id)
    }

    /// Whether code written in `from` may name `def`.
    #[cfg(vesper_port)]
    pub fn visible_from(&self, from: PackageId, def: DefId) -> Result<(), ForgeError> {
        let info = self.definitions.get(&def);
        let pkg = self.packages.get(&from);
        let is_dep = pkg.is_some_and(|p| p.dependencies.contains(&def.package));
        let vis = info.map_or(Visibility::Public, |i| i.visibility);
        crate::port::registry_visible_from(from, def, info.is_some(), pkg.is_some(), is_dep, vis)
    }

    #[cfg(not(vesper_port))]
    pub fn visible_from(&self, from: PackageId, def: DefId) -> Result<(), ForgeError> {
        self.visible_from_reference(from, def)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn visible_from_reference(&self, from: PackageId, def: DefId) -> Result<(), ForgeError> {
        let info = self
            .definitions
            .get(&def)
            .ok_or(ForgeError::UnknownDefinition(def))?;
        if def.package == from {
            return Ok(());
        }
        let pkg = self
            .packages
            .get(&from)
            .ok_or(ForgeError::UnknownPackage(from))?;
        if !pkg.dependencies.contains(&def.package) {
            return Err(ForgeError::NotADependency { from, def });
        }
        if info.visibility != Visibility::Public {
            return Err(ForgeError::PrivateDefinition { from, def });
        }
        Ok(())
    }

    /// Validates an untrusted pre-resolved `DefId` claim on a token written
    /// by code in package `from`, whose printed text is `printed`.
    ///
    /// The claim must name an existing definition visible from `from`, and the
    /// printed path must be the registry's path for it (so diagnostics cannot
    /// display one name while the identity is another).
    #[cfg(vesper_port)]
    pub fn validate_claim(
        &self,
        from: PackageId,
        printed: &str,
        def: DefId,
    ) -> Result<&DefInfo, ForgeError> {
        if let Err(err) = self.visible_from(from, def) {
            let _ = crate::port::registry_claim_error_code(&err);
            return Err(err);
        }
        let info = &self.definitions[&def];
        if !crate::port::registry_claim_matches_printed(info.path == printed) {
            return Err(ForgeError::PrintedNameMismatch {
                def,
                printed: printed.to_owned(),
                registered: info.path.clone(),
            });
        }
        Ok(info)
    }

    #[cfg(not(vesper_port))]
    pub fn validate_claim(
        &self,
        from: PackageId,
        printed: &str,
        def: DefId,
    ) -> Result<&DefInfo, ForgeError> {
        self.validate_claim_reference(from, printed, def)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn validate_claim_reference(
        &self,
        from: PackageId,
        printed: &str,
        def: DefId,
    ) -> Result<&DefInfo, ForgeError> {
        self.visible_from_reference(from, def)?;
        let info = &self.definitions[&def];
        if info.path != printed {
            return Err(ForgeError::PrintedNameMismatch {
                def,
                printed: printed.to_owned(),
                registered: info.path.clone(),
            });
        }
        Ok(info)
    }
}

#[cfg(all(test, vesper_port))]
mod tests {
    use super::*;

    #[test]
    fn vesper_registry_matches_reference() {
        let mut reg = DefinitionRegistry::new();
        let p1 = PackageId(1);
        let p2 = PackageId(2);
        let p3 = PackageId(3);
        let p_missing = PackageId(99);
        reg.add_package(PackageInfo {
            id: p1,
            name: "p1".into(),
            dependencies: [p2].into_iter().collect(),
        })
        .unwrap();
        reg.add_package(PackageInfo {
            id: p2,
            name: "p2".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        reg.add_package(PackageInfo {
            id: p3,
            name: "p3".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        let d_pub = DefId {
            package: p2,
            item: 1,
        };
        let d_priv = DefId {
            package: p2,
            item: 2,
        };
        let d_missing = DefId {
            package: p2,
            item: 99,
        };
        reg.add_definition(DefInfo {
            id: d_pub,
            path: "p2::pub_fn".into(),
            kind: DefKind::Function,
            visibility: Visibility::Public,
        })
        .unwrap();
        reg.add_definition(DefInfo {
            id: d_priv,
            path: "p2::priv_fn".into(),
            kind: DefKind::Function,
            visibility: Visibility::Package,
        })
        .unwrap();

        for from in [p1, p2, p3, p_missing] {
            for def in [d_pub, d_priv, d_missing] {
                assert_eq!(
                    reg.visible_from(from, def),
                    reg.visible_from_reference(from, def),
                    "visible_from({from}, {def})"
                );
                for printed in ["p2::pub_fn", "p2::priv_fn", "wrong::name"] {
                    assert_eq!(
                        reg.validate_claim(from, printed, def),
                        reg.validate_claim_reference(from, printed, def),
                        "validate_claim({from}, {printed}, {def})"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_registry() {
        const ITERS: usize = 20000;
        const EPOCHS: usize = 15;
        let mut reg = DefinitionRegistry::new();
        let p1 = PackageId(1);
        let p2 = PackageId(2);
        reg.add_package(PackageInfo {
            id: p1,
            name: "p1".into(),
            dependencies: [p2].into_iter().collect(),
        })
        .unwrap();
        reg.add_package(PackageInfo {
            id: p2,
            name: "p2".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        let def = DefId {
            package: p2,
            item: 1,
        };
        reg.add_definition(DefInfo {
            id: def,
            path: "p2::pub_fn".into(),
            kind: DefKind::Function,
            visibility: Visibility::Public,
        })
        .unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(reg.validate_claim(
                std::hint::black_box(p1),
                std::hint::black_box("p2::pub_fn"),
                std::hint::black_box(def),
            ));
        };
        let rust = || {
            let _ = std::hint::black_box(reg.validate_claim_reference(
                std::hint::black_box(p1),
                std::hint::black_box("p2::pub_fn"),
                std::hint::black_box(def),
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "forge::registry port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn registry_add_checks_match_rust() {
        let mut reg = DefinitionRegistry::new();
        let p1 = PackageId(1);
        let p2 = PackageId(2);
        reg.add_package(PackageInfo {
            id: p1,
            name: "p1".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        let d1 = DefId {
            package: p1,
            item: 0,
        };
        let d2 = DefId {
            package: p1,
            item: 1,
        };
        let d_unknown = DefId {
            package: p2,
            item: 0,
        };
        reg.add_definition(DefInfo {
            id: d1,
            path: "p1::a".into(),
            kind: DefKind::Function,
            visibility: Visibility::Public,
        })
        .unwrap();
        for p in [p1, p2] {
            assert_eq!(
                crate::port::registry_check_add_package(p, reg.package(p).is_some()),
                reg.check_add_package_rust(p)
            );
        }
        for d in [d1, d2, d_unknown] {
            assert_eq!(
                crate::port::registry_check_add_definition(
                    d,
                    reg.package(d.package).is_some(),
                    reg.definition(d).is_some(),
                ),
                reg.check_add_definition_rust(d)
            );
        }
    }
}
