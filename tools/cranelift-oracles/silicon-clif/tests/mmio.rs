//! MMIO hazards of Cranelift functions over the vendor RP2040 SVD and the
//! `vsim32` fixture.

mod common;

use common::{Mmio, mmio_fn};
use oracle_silicon_clif::hazard::{MmioPolicy, check_function};
use vesper_silicon::hazard::{RULE_RC_READ, RULE_RMW_W1C, RULE_UNKNOWN, RULE_WRITE_RO};
use vesper_silicon::svd::DeviceModel;

const RP2040_SVD: &str =
    include_str!("../../../../crates/vesper-silicon/fixtures/rp2040/RP2040.svd");
const VSIM32_SVD: &str = include_str!("../../../../crates/vesper-silicon/fixtures/vsim32.svd");

fn rp2040() -> DeviceModel {
    DeviceModel::from_svd(RP2040_SVD).expect("RP2040.svd parses")
}

fn vsim32() -> DeviceModel {
    DeviceModel::from_svd(VSIM32_SVD).expect("fixture parses")
}

#[test]
fn hazards_on_real_registers_in_cranelift_ir() {
    let m = rp2040();
    let fcs = m.register("ADC.FCS").unwrap().address;
    let fifo = m.register("ADC.FIFO").unwrap().address;
    let f = mmio_fn(
        "adc_irq",
        &[
            Mmio::Rmw(fcs, 1),
            Mmio::Load(fifo),
            Mmio::StoreConst(fcs, 1 << 10),
        ],
    );
    let r = check_function(&f, &m, &MmioPolicy::default());
    let rules: Vec<_> = r.findings.iter().map(|x| x.rule).collect();
    assert_eq!(rules, [RULE_RMW_W1C, RULE_RC_READ], "{:?}", r.findings);
    // Declaring the function a consumer of ADC.FIFO accepts the pop.
    let mut pol = MmioPolicy::default();
    pol.consumers
        .insert("ADC.FIFO".into(), vec!["adc_irq".into()]);
    let r = check_function(&f, &m, &pol);
    assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
    assert_eq!(r.mmio_accesses, 4);
}

#[test]
fn cranelift_mmio_pass() {
    let m = vsim32();
    let pol = MmioPolicy {
        consumers: [("UART0.RXDATA".to_string(), vec!["uart_pop".to_string()])].into(),
    };
    let check = |name: &str, ops: &[Mmio]| -> Vec<&'static str> {
        let rep = check_function(&mmio_fn(name, ops), &m, &pol);
        rep.findings.into_iter().map(|f| f.rule).collect()
    };
    assert!(check("ack", &[Mmio::StoreConst(0x4002_8010, 1)]).is_empty());
    assert_eq!(
        check("ack_rmw", &[Mmio::Rmw(0x4002_8010, 1)]),
        [RULE_RMW_W1C]
    );
    assert!(check("enable", &[Mmio::Rmw(0x4001_3000, 1 << 6)]).is_empty());
    assert_eq!(check("peek", &[Mmio::Load(0x4000_4000)]), [RULE_RC_READ]);
    assert!(check("uart_pop", &[Mmio::Load(0x4000_4000)]).is_empty());
    assert_eq!(
        check("ro", &[Mmio::StoreConst(0x4002_8000, 7)]),
        [RULE_WRITE_RO]
    );
    assert_eq!(
        check("ro_bits", &[Mmio::StoreConst(0x4000_4008, 0x30)]),
        [RULE_WRITE_RO]
    );
    assert_eq!(
        check("wild", &[Mmio::StoreConst(0x5000_0000, 1)]),
        [RULE_UNKNOWN]
    );
    // Extending loads and truncating stores are MMIO accesses too.
    assert_eq!(check("peek8", &[Mmio::Uload8(0x4000_4000)]), [RULE_RC_READ]);
    assert_eq!(
        check("ro8", &[Mmio::Istore8(0x4002_8000, 1)]),
        [RULE_WRITE_RO]
    );
    assert!(check("ack8", &[Mmio::Istore8(0x4002_8010, 1)]).is_empty());
    // An RMW split across blocks through a block parameter is still an RMW.
    assert_eq!(
        check("split", &[Mmio::RmwAcrossBlocks(0x4002_8010, 1)]),
        [RULE_RMW_W1C]
    );
    assert!(check("split_ok", &[Mmio::RmwAcrossBlocks(0x4001_3000, 1 << 6)]).is_empty());
    // Load via base + immediate offset resolves the same register.
    let rep = check_function(&mmio_fn("sr", &[Mmio::Load(0x4001_3008)]), &m, &pol);
    assert_eq!(rep.mmio_accesses, 1);
    assert!(rep.findings.is_empty());
}
