//! CMSIS-SVD register model (§26.1 item 4).
//!
//! Parsing is done by the `svd-parser` crate (with `derivedFrom`, `dim`
//! arrays and register-property inheritance expanded); this module turns the
//! parsed device into a flat register model whose every field carries one
//! [`FieldAccess`] kind. SVD combinations this model does not represent are
//! rejected with [`SvdError::UnsupportedAccess`] rather than approximated.
//!
//! Supported `readAction`s are `clear` ([`FieldAccess::ReadToClear`]) and
//! `modify` ([`FieldAccess::ReadSideEffect`] / [`FieldAccess::ReadSideEffectWrite`]:
//! the RP2040 SVD marks FIFO pops, latching timer reads and hardware
//! spinlocks this way); `set` and `modifyExternal` are rejected.

#[cfg(any(not(vesper_port), test))]
use std::collections::BTreeSet;

#[cfg(any(not(vesper_port), test))]
use svd_parser::svd::{
    self, Access, ModifiedWriteValues, ReadAction, RegisterCluster, RegisterProperties,
};

// The port-backed build decides access kinds and register classes in Vesper
// (vesper/src/svd.ves); the Rust functions below are the reference and the
// default build.
#[cfg(vesper_port)]
mod port;

/// Register widths in bits the model supports.
#[cfg(any(not(vesper_port), test))]
const REGISTER_SIZES: [u32; 4] = [8, 16, 32, 64];

/// Access kind of one bitfield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldAccess {
    ReadWrite,
    ReadOnly,
    WriteOnly,
    /// `modifiedWriteValues=oneToClear`: writing 1 clears, writing 0 keeps.
    Write1ToClear,
    /// `readAction=clear`: reading returns the value and clears it.
    ReadToClear,
    /// `modifiedWriteValues=oneToSet`.
    Write1ToSet,
    /// `modifiedWriteValues=oneToToggle`.
    Write1ToToggle,
    /// `modifiedWriteValues=zeroToClear`: writing 0 clears, writing 1 keeps.
    Write0ToClear,
    /// `readAction=modify` on a read-only field: a read has a side effect
    /// (pops a FIFO, latches a counter); it must be an explicit consume.
    ReadSideEffect,
    /// `readAction=modify` on a writable field (a FIFO data register such
    /// as a UART `DR`, or a hardware spinlock): reads are consuming, writes
    /// are plain writes.
    ReadSideEffectWrite,
}

impl FieldAccess {
    /// Writing back a value just read would change state: read-modify-write
    /// is a hazard for these kinds.
    pub fn rmw_hazard(self) -> bool {
        matches!(
            self,
            FieldAccess::Write1ToClear | FieldAccess::Write1ToToggle | FieldAccess::Write0ToClear
        )
    }

    pub fn readable(self) -> bool {
        !matches!(self, FieldAccess::WriteOnly)
    }

    pub fn writable(self) -> bool {
        !matches!(
            self,
            FieldAccess::ReadOnly | FieldAccess::ReadToClear | FieldAccess::ReadSideEffect
        )
    }

    /// A CPU read changes device state (`readAction=clear` or `modify`), so
    /// it may only happen as an explicit consume.
    pub fn consuming_read(self) -> bool {
        matches!(
            self,
            FieldAccess::ReadToClear
                | FieldAccess::ReadSideEffect
                | FieldAccess::ReadSideEffectWrite
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldModel {
    pub name: String,
    pub offset: u32,
    pub width: u32,
    pub access: FieldAccess,
}

impl FieldModel {
    pub fn mask(&self) -> u64 {
        let ones = if self.width >= u64::BITS {
            u64::MAX
        } else {
            (1u64 << self.width) - 1
        };
        ones << self.offset
    }
}

/// How a whole register may be bound by the typed MMIO API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterClass {
    /// Every field read-only.
    ReadOnly,
    /// Every field write-only.
    WriteOnly,
    /// Contains a read-to-clear field, or only read-side-effect and
    /// read-only fields: reads are consuming and there are no writes.
    ReadToClear,
    /// Contains a `readAction=modify` field and writable fields (FIFO data
    /// registers, hardware spinlocks): reads are consuming, writes are plain.
    ConsumeWrite,
    /// Contains a W1C/W1T/W0C field: no read-modify-write.
    WriteClear,
    /// Plain read/write (read-only and write-1-to-set bits may be mixed in).
    ReadWrite,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterModel {
    /// `PERIPHERAL.REGISTER` (cluster names joined with `.`).
    pub path: String,
    pub name: String,
    pub offset: u32,
    pub address: u64,
    pub size_bits: u32,
    pub reset_value: u64,
    pub fields: Vec<FieldModel>,
}

impl RegisterModel {
    pub fn mask_where(&self, pred: impl Fn(FieldAccess) -> bool) -> u64 {
        self.fields
            .iter()
            .filter(|f| pred(f.access))
            .fold(0, |m, f| m | f.mask())
    }

    pub fn width_mask(&self) -> u64 {
        if self.size_bits >= u64::BITS {
            u64::MAX
        } else {
            (1u64 << self.size_bits) - 1
        }
    }

    pub fn has(&self, a: FieldAccess) -> bool {
        self.fields.iter().any(|f| f.access == a)
    }

    pub fn field(&self, name: &str) -> Option<&FieldModel> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn class(&self) -> RegisterClass {
        #[cfg(vesper_port)]
        {
            port::class(&self.fields)
        }
        #[cfg(not(vesper_port))]
        {
            self.class_rust()
        }
    }

    #[cfg(any(not(vesper_port), test))]
    fn class_rust(&self) -> RegisterClass {
        if self
            .fields
            .iter()
            .all(|f| f.access == FieldAccess::ReadOnly)
        {
            RegisterClass::ReadOnly
        } else if self
            .fields
            .iter()
            .all(|f| f.access == FieldAccess::WriteOnly)
        {
            RegisterClass::WriteOnly
        } else if self.has(FieldAccess::ReadToClear) {
            RegisterClass::ReadToClear
        } else if self.fields.iter().any(|f| f.access.consuming_read()) {
            if self.fields.iter().any(|f| f.access.writable()) {
                RegisterClass::ConsumeWrite
            } else {
                RegisterClass::ReadToClear
            }
        } else if self.fields.iter().any(|f| f.access.rmw_hazard()) {
            RegisterClass::WriteClear
        } else {
            RegisterClass::ReadWrite
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeripheralModel {
    pub name: String,
    pub base_address: u64,
    pub registers: Vec<RegisterModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceModel {
    pub name: String,
    pub peripherals: Vec<PeripheralModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvdError {
    Parse(String),
    UnsupportedAccess {
        register: String,
        field: String,
        detail: String,
    },
    MissingSize {
        register: String,
    },
    UnsupportedSize {
        register: String,
        bits: u32,
    },
    FieldOutOfRange {
        register: String,
        field: String,
    },
    FieldOverlap {
        register: String,
        field: String,
    },
    DuplicateRegister {
        path: String,
    },
    AddressOverflow {
        register: String,
    },
}

impl std::fmt::Display for SvdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SvdError {}

impl DeviceModel {
    /// Parses CMSIS-SVD XML and builds the register model.
    #[cfg(vesper_port)]
    pub fn from_svd(xml: &str) -> Result<Self, SvdError> {
        port::from_svd(xml)
    }

    #[cfg(not(vesper_port))]
    pub fn from_svd(xml: &str) -> Result<Self, SvdError> {
        Self::from_svd_rust(xml)
    }

    #[cfg(any(not(vesper_port), test))]
    pub fn from_svd_rust(xml: &str) -> Result<Self, SvdError> {
        let config = svd_parser::Config::default()
            .expand(true)
            .expand_properties(true);
        let device = svd_parser::parse_with_config(xml, &config)
            .map_err(|e| SvdError::Parse(format!("{e:#}")))?;
        Self::from_device(&device)
    }

    #[cfg(any(not(vesper_port), test))]
    pub fn from_device(device: &svd::Device) -> Result<Self, SvdError> {
        let mut peripherals = Vec::new();
        let mut paths = BTreeSet::new();
        for p in &device.peripherals {
            let mut registers = Vec::new();
            let props = inherit(
                &p.default_register_properties,
                &device.default_register_properties,
            );
            if let Some(children) = &p.registers {
                collect(&p.name, p.base_address, 0, &props, children, &mut registers)?;
            }
            for r in &registers {
                if !paths.insert(r.path.clone()) {
                    return Err(SvdError::DuplicateRegister {
                        path: r.path.clone(),
                    });
                }
            }
            peripherals.push(PeripheralModel {
                name: p.name.clone(),
                base_address: p.base_address,
                registers,
            });
        }
        Ok(Self {
            name: device.name.clone(),
            peripherals,
        })
    }

    pub fn peripheral(&self, name: &str) -> Option<&PeripheralModel> {
        self.peripherals.iter().find(|p| p.name == name)
    }

    /// Looks up `PERIPHERAL.REGISTER`.
    pub fn register(&self, path: &str) -> Option<&RegisterModel> {
        self.peripherals
            .iter()
            .flat_map(|p| p.registers.iter())
            .find(|r| r.path == path)
    }

    /// The register at an absolute address, if any.
    pub fn register_at(&self, address: u64) -> Option<&RegisterModel> {
        self.peripherals
            .iter()
            .flat_map(|p| p.registers.iter())
            .find(|r| r.address == address)
    }
}

#[cfg(any(not(vesper_port), test))]
fn collect(
    prefix: &str,
    base: u64,
    offset: u32,
    props: &RegisterProperties,
    children: &[RegisterCluster],
    out: &mut Vec<RegisterModel>,
) -> Result<(), SvdError> {
    for child in children {
        match child {
            RegisterCluster::Register(r) => {
                let path = format!("{prefix}.{}", r.name);
                let rp = inherit(&r.properties, props);
                let size = rp.size.ok_or_else(|| SvdError::MissingSize {
                    register: path.clone(),
                })?;
                if !REGISTER_SIZES.contains(&size) {
                    return Err(SvdError::UnsupportedSize {
                        register: path,
                        bits: size,
                    });
                }
                let off = offset.checked_add(r.address_offset).ok_or_else(|| {
                    SvdError::AddressOverflow {
                        register: path.clone(),
                    }
                })?;
                let address =
                    base.checked_add(u64::from(off))
                        .ok_or_else(|| SvdError::AddressOverflow {
                            register: path.clone(),
                        })?;
                let mut fields = Vec::new();
                let mut used = 0u64;
                let reg_fields: Vec<&svd::FieldInfo> =
                    r.fields.iter().flatten().map(|f| &**f).collect();
                if reg_fields.is_empty() {
                    let access = classify(
                        &path,
                        &r.name,
                        rp.access,
                        r.modified_write_values,
                        r.read_action,
                    )?;
                    fields.push(FieldModel {
                        name: r.name.clone(),
                        offset: 0,
                        width: size,
                        access,
                    });
                }
                for f in reg_fields {
                    let fend = f.bit_range.offset.checked_add(f.bit_range.width);
                    if f.bit_range.width == 0 || fend.is_none_or(|e| e > size) {
                        return Err(SvdError::FieldOutOfRange {
                            register: path,
                            field: f.name.clone(),
                        });
                    }
                    let access = classify(
                        &path,
                        &f.name,
                        f.access.or(rp.access),
                        f.modified_write_values.or(r.modified_write_values),
                        f.read_action.or(r.read_action),
                    )?;
                    let model = FieldModel {
                        name: f.name.clone(),
                        offset: f.bit_range.offset,
                        width: f.bit_range.width,
                        access,
                    };
                    if used & model.mask() != 0 {
                        return Err(SvdError::FieldOverlap {
                            register: path,
                            field: f.name.clone(),
                        });
                    }
                    used |= model.mask();
                    fields.push(model);
                }
                fields.sort_by_key(|f| f.offset);
                out.push(RegisterModel {
                    path,
                    name: r.name.clone(),
                    offset: off,
                    address,
                    size_bits: size,
                    reset_value: rp.reset_value.unwrap_or(0),
                    fields,
                });
            }
            RegisterCluster::Cluster(c) => {
                let cp = inherit(&c.default_register_properties, props);
                let off = offset.checked_add(c.address_offset).ok_or_else(|| {
                    SvdError::AddressOverflow {
                        register: format!("{prefix}.{}", c.name),
                    }
                })?;
                collect(
                    &format!("{prefix}.{}", c.name),
                    base,
                    off,
                    &cp,
                    &c.children,
                    out,
                )?;
            }
        }
    }
    Ok(())
}

/// Inherit unset register properties from the enclosing scope.
#[cfg(any(not(vesper_port), test))]
fn inherit(own: &RegisterProperties, parent: &RegisterProperties) -> RegisterProperties {
    let mut p = *own;
    p.size = own.size.or(parent.size);
    p.access = own.access.or(parent.access);
    p.protection = own.protection.or(parent.protection);
    p.reset_value = own.reset_value.or(parent.reset_value);
    p.reset_mask = own.reset_mask.or(parent.reset_mask);
    p
}

#[cfg(any(not(vesper_port), test))]
fn classify(
    register: &str,
    field: &str,
    access: Option<Access>,
    mwv: Option<ModifiedWriteValues>,
    read_action: Option<ReadAction>,
) -> Result<FieldAccess, SvdError> {
    #[cfg(vesper_port)]
    {
        port::classify(register, field, access, mwv, read_action)
    }
    #[cfg(not(vesper_port))]
    {
        classify_rust(register, field, access, mwv, read_action)
    }
}

#[cfg(any(not(vesper_port), test))]
fn classify_rust(
    register: &str,
    field: &str,
    access: Option<Access>,
    mwv: Option<ModifiedWriteValues>,
    read_action: Option<ReadAction>,
) -> Result<FieldAccess, SvdError> {
    let unsupported = |detail: String| SvdError::UnsupportedAccess {
        register: register.to_string(),
        field: field.to_string(),
        detail,
    };
    let access = access.unwrap_or(Access::ReadWrite);
    let (read_clears, read_modifies) = match read_action {
        None => (false, false),
        Some(ReadAction::Clear) => (true, false),
        Some(ReadAction::Modify) => (false, true),
        Some(other) => return Err(unsupported(format!("readAction={other:?}"))),
    };
    let kind = match access {
        Access::ReadOnly => {
            if mwv.is_some_and(|m| m != ModifiedWriteValues::Modify) {
                return Err(unsupported(
                    "modifiedWriteValues on a read-only field".to_string(),
                ));
            }
            if read_clears {
                FieldAccess::ReadToClear
            } else if read_modifies {
                FieldAccess::ReadSideEffect
            } else {
                FieldAccess::ReadOnly
            }
        }
        Access::WriteOnly | Access::WriteOnce => {
            if read_clears || read_modifies {
                return Err(unsupported("readAction on a write-only field".to_string()));
            }
            match mwv {
                None | Some(ModifiedWriteValues::Modify) => FieldAccess::WriteOnly,
                Some(m) => {
                    return Err(unsupported(format!(
                        "write-only with modifiedWriteValues={m:?}"
                    )));
                }
            }
        }
        Access::ReadWrite | Access::ReadWriteOnce => {
            let w = match mwv {
                None | Some(ModifiedWriteValues::Modify) => FieldAccess::ReadWrite,
                Some(ModifiedWriteValues::OneToClear) => FieldAccess::Write1ToClear,
                Some(ModifiedWriteValues::OneToSet) => FieldAccess::Write1ToSet,
                Some(ModifiedWriteValues::OneToToggle) => FieldAccess::Write1ToToggle,
                Some(ModifiedWriteValues::ZeroToClear) => FieldAccess::Write0ToClear,
                Some(m) => return Err(unsupported(format!("modifiedWriteValues={m:?}"))),
            };
            if (read_clears || read_modifies) && w != FieldAccess::ReadWrite {
                return Err(unsupported(
                    "readAction with modifiedWriteValues".to_string(),
                ));
            }
            if read_clears {
                FieldAccess::ReadToClear
            } else if read_modifies {
                FieldAccess::ReadSideEffectWrite
            } else {
                w
            }
        }
    };
    Ok(kind)
}

/// Differential test of the port-backed classification and register classes
/// against the Rust reference, over every input combination.
#[cfg(all(test, vesper_port))]
mod port_differential {
    use super::*;

    const ACCESSES: [Option<Access>; 6] = [
        None,
        Some(Access::ReadOnly),
        Some(Access::WriteOnly),
        Some(Access::ReadWrite),
        Some(Access::WriteOnce),
        Some(Access::ReadWriteOnce),
    ];
    const MWVS: [Option<ModifiedWriteValues>; 10] = [
        None,
        Some(ModifiedWriteValues::OneToSet),
        Some(ModifiedWriteValues::ZeroToSet),
        Some(ModifiedWriteValues::OneToClear),
        Some(ModifiedWriteValues::ZeroToClear),
        Some(ModifiedWriteValues::OneToToggle),
        Some(ModifiedWriteValues::ZeroToToggle),
        Some(ModifiedWriteValues::Clear),
        Some(ModifiedWriteValues::Set),
        Some(ModifiedWriteValues::Modify),
    ];
    const READ_ACTIONS: [Option<ReadAction>; 5] = [
        None,
        Some(ReadAction::Clear),
        Some(ReadAction::Set),
        Some(ReadAction::Modify),
        Some(ReadAction::ModifyExternal),
    ];
    /// Most fields of a register in the class enumeration.
    const MAX_FIELDS: usize = 4;

    #[test]
    fn classify_matches_the_rust_reference() {
        let mut cases = 0;
        for access in ACCESSES {
            for mwv in MWVS {
                for read_action in READ_ACTIONS {
                    assert_eq!(
                        classify("P.R", "F", access, mwv, read_action),
                        classify_rust("P.R", "F", access, mwv, read_action),
                        "{access:?} {mwv:?} {read_action:?}"
                    );
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 300);
    }

    fn register(access: &[FieldAccess]) -> RegisterModel {
        RegisterModel {
            path: "P.R".into(),
            name: "R".into(),
            offset: 0,
            address: 0,
            size_bits: 32,
            reset_value: 0,
            fields: access
                .iter()
                .enumerate()
                .map(|(i, a)| FieldModel {
                    name: format!("F{i}"),
                    offset: i as u32,
                    width: 1,
                    access: *a,
                })
                .collect(),
        }
    }

    #[test]
    fn register_class_matches_the_rust_reference() {
        const KINDS: [FieldAccess; 10] = [
            FieldAccess::ReadWrite,
            FieldAccess::ReadOnly,
            FieldAccess::WriteOnly,
            FieldAccess::Write1ToClear,
            FieldAccess::ReadToClear,
            FieldAccess::Write1ToSet,
            FieldAccess::Write1ToToggle,
            FieldAccess::Write0ToClear,
            FieldAccess::ReadSideEffect,
            FieldAccess::ReadSideEffectWrite,
        ];
        let mut cases = 0;
        let mut current: Vec<FieldAccess> = Vec::new();
        fn walk(
            current: &mut Vec<FieldAccess>,
            cases: &mut usize,
            kinds: &[FieldAccess],
            depth: usize,
        ) {
            let r = register(current);
            assert_eq!(r.class(), r.class_rust(), "{current:?}");
            *cases += 1;
            if depth == MAX_FIELDS {
                return;
            }
            for k in kinds {
                current.push(*k);
                walk(current, cases, kinds, depth + 1);
                current.pop();
            }
        }
        walk(&mut current, &mut cases, &KINDS, 0);
        // 1 + 10 + 100 + 1000 + 10000 field sequences.
        assert_eq!(cases, 11_111);
    }

    #[test]
    fn from_svd_matches_the_rust_reference() {
        let vsim = include_str!("../fixtures/vsim32.svd");
        assert_eq!(
            DeviceModel::from_svd(vsim).unwrap(),
            DeviceModel::from_svd_rust(vsim).unwrap()
        );

        let rp2040 = include_str!("../fixtures/rp2040/RP2040.svd");
        assert_eq!(
            DeviceModel::from_svd(rp2040).unwrap(),
            DeviceModel::from_svd_rust(rp2040).unwrap()
        );

        let cluster_dim = r#"
<device>
  <name>CLUSTER_DIM</name>
  <size>32</size>
  <peripherals>
    <peripheral>
      <name>DMA</name>
      <baseAddress>0x40000000</baseAddress>
      <registers>
        <cluster>
          <name>CH%s</name>
          <addressOffset>0x10</addressOffset>
          <dim>2</dim>
          <dimIncrement>0x20</dimIncrement>
          <register>
            <name>CTRL</name>
            <addressOffset>0x0</addressOffset>
            <fields>
              <field>
                <name>EN</name>
                <bitRange>[0:0]</bitRange>
              </field>
              <field>
                <name>ERR</name>
                <bitOffset>1</bitOffset>
                <bitWidth>1</bitWidth>
                <modifiedWriteValues>oneToClear</modifiedWriteValues>
              </field>
            </fields>
          </register>
        </cluster>
      </registers>
    </peripheral>
  </peripherals>
</device>
"#;
        assert_eq!(
            DeviceModel::from_svd(cluster_dim).unwrap(),
            DeviceModel::from_svd_rust(cluster_dim).unwrap()
        );

        // Error parity checks.
        for bad in [
            "",
            "<device>",
            "<device><name>X</name><peripherals><peripheral><name>P</name><baseAddress>0x0</baseAddress><registers><register><name>R</name><addressOffset>0x0</addressOffset><size>32</size><fields><field><name>F</name><bitRange>[0:0]</bitRange><readAction>set</readAction></field></fields></register></registers></peripheral></peripherals></device>",
        ] {
            assert!(
                DeviceModel::from_svd(bad).is_err(),
                "expected err for {bad}"
            );
            assert!(
                DeviceModel::from_svd_rust(bad).is_err(),
                "expected rust err for {bad}"
            );
        }
    }
}
