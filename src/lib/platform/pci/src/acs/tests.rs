//! Host tests of [`super`].

extern crate std;

use std::vec::Vec;

use super::*;

const ALL: Services = Services {
    offered: WANTED,
    on: WANTED,
};
const NONE: Services = Services { offered: 0, on: 0 };

fn at(bus: u8, device: u8, function: u8) -> Address {
    Address::new(0, bus, device, function).expect("an address")
}

fn port(address: Address, secondary: u8, kind: Kind, services: Services) -> Port {
    Port {
        address,
        secondary,
        kind,
        services,
    }
}

/// A root port 00:01.0 with a drive at 01:00.0; one at 00:02.0 with a
/// switch: 02:00.0 up, 03:00.0 and 03:01.0 down, a function below each.
fn machine() -> (Vec<Address>, Vec<Port>) {
    let ports = std::vec![
        port(at(0, 1, 0), 1, Kind::Root, ALL),
        port(at(0, 2, 0), 2, Kind::Root, ALL),
        port(at(2, 0, 0), 3, Kind::Upstream, NONE),
        port(at(3, 0, 0), 4, Kind::Downstream, ALL),
        port(at(3, 1, 0), 5, Kind::Downstream, ALL),
    ];
    let mut functions: Vec<Address> = ports.iter().map(|port| port.address).collect();
    functions.extend([at(0, 0, 0), at(1, 0, 0), at(4, 0, 0), at(5, 0, 0)]);
    (functions, ports)
}

fn ask(function: Address, (functions, ports): &(Vec<Address>, Vec<Port>)) -> Reach {
    reach(function, &functions.iter().copied(), ports)
}

/// Verifies: L.iommu.120
#[test]
fn a_function_alone_below_ports_that_stop_is_confined_and_one_in_the_root_is_not_known() {
    let machine = machine();
    for function in [at(1, 0, 0), at(4, 0, 0), at(5, 0, 0), at(2, 0, 0)] {
        assert_eq!(ask(function, &machine), Reach::Confined, "{function}");
    }
    assert_eq!(ask(at(0, 0, 0), &machine), Reach::Unknown);
    assert_eq!(ask(at(0, 1, 0), &machine), Reach::Unknown);
}

/// Verifies: L.iommu.120
#[test]
fn a_port_that_does_not_stop_opens_what_is_below_it_and_nothing_else() {
    let mut machine = machine();
    machine.1[1].services = NONE;
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Confined);
    for function in [at(2, 0, 0), at(4, 0, 0), at(5, 0, 0)] {
        assert_eq!(ask(function, &machine), Reach::Open, "{function}");
    }
    let mut machine = self::machine();
    machine.1[3].services = NONE;
    assert_eq!(ask(at(4, 0, 0), &machine), Reach::Open);
    assert_eq!(ask(at(5, 0, 0), &machine), Reach::Confined);
}

/// Verifies: L.iommu.120
#[test]
fn a_root_port_may_offer_no_redirection_and_a_switch_s_port_may_not() {
    let checks_source = Services {
        offered: SOURCE_VALIDATION,
        on: SOURCE_VALIDATION,
    };
    let mut machine = machine();
    machine.1[0].services = checks_source;
    machine.1[3].services = checks_source;
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Confined);
    assert_eq!(ask(at(4, 0, 0), &machine), Reach::Open);
    // Offered and not taken is not the same as not offered.
    machine.1[0].services = Services {
        offered: WANTED,
        on: SOURCE_VALIDATION,
    };
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Open);
    machine.1[0].services = Services {
        offered: WANTED,
        on: UPWARD,
    };
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Open);
}

/// Verifies: L.iommu.120
#[test]
fn a_neighbour_at_any_level_opens_it() {
    for neighbour in [at(1, 0, 1), at(1, 3, 0)] {
        let mut machine = machine();
        machine.0.push(neighbour);
        assert_eq!(ask(at(1, 0, 0), &machine), Reach::Open, "{neighbour}");
        assert_eq!(ask(at(5, 0, 0), &machine), Reach::Confined);
    }
    // Beside the switch's upstream port, among its downstream ports, and
    // in the root port's slot.
    for neighbour in [at(2, 0, 1), at(3, 2, 0), at(0, 2, 1)] {
        let mut machine = machine();
        machine.0.push(neighbour);
        assert_eq!(ask(at(5, 0, 0), &machine), Reach::Open, "{neighbour}");
        assert_eq!(ask(at(1, 0, 0), &machine), Reach::Confined);
    }
    // Another root port in the slot is what a chipset has.
    let mut machine = machine();
    machine.0.push(at(0, 2, 1));
    machine.1.push(port(at(0, 2, 1), 6, Kind::Root, NONE));
    assert_eq!(ask(at(5, 0, 0), &machine), Reach::Confined);
}

/// Verifies: L.iommu.120
#[test]
fn an_aliasing_bridge_a_bus_of_two_bridges_and_a_loop_are_open() {
    let mut machine = machine();
    machine.1[0].kind = Kind::Other;
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Open);
    let mut machine = self::machine();
    machine.1.push(port(at(0, 3, 0), 1, Kind::Root, ALL));
    assert_eq!(ask(at(1, 0, 0), &machine), Reach::Open);
    let ports = [port(at(7, 0, 0), 7, Kind::Root, ALL)];
    assert_eq!(
        reach(at(7, 0, 0), &[at(7, 0, 0)].into_iter(), &ports),
        Reach::Open
    );
}

/// One function with an ACS capability at 0x100: its capability register,
/// its control register, and the control bits it keeps.
struct One {
    offers: u16,
    control: u16,
    keeps: u16,
    writes: usize,
}

impl ConfigSpace for One {
    fn read8(&self, function: Address, offset: u16) -> u8 {
        (self.read32(function, offset & !3) >> (8 * (offset & 3))) as u8
    }
    fn read16(&self, function: Address, offset: u16) -> u16 {
        (self.read32(function, offset & !3) >> (8 * (offset & 2))) as u16
    }
    fn read32(&self, _: Address, offset: u16) -> u32 {
        match offset {
            0x100 => 0x0001_000D,
            0x104 => u32::from(self.offers) | u32::from(self.control) << 16,
            _ => 0,
        }
    }
    fn write16(&mut self, _: Address, offset: u16, value: u16) {
        assert_eq!(offset, 0x106, "the control register alone");
        self.control = value & self.keeps;
        self.writes += 1;
    }
    fn write32(&mut self, _: Address, _: u16, _: u32) {
        panic!("a 32-bit write");
    }
}

/// Verifies: L.iommu.119
#[test]
fn what_is_offered_is_turned_on_and_read_back_and_the_other_bits_are_kept() {
    let other = 1 << 9;
    let mut one = One {
        offers: 0x7F,
        control: other | EGRESS_CONTROL | DIRECT_TRANSLATED,
        keeps: u16::MAX,
        writes: 0,
    };
    let services = turn_on(&mut one, at(0, 1, 0)).expect("a good list");
    assert_eq!(one.control, other | WANTED);
    assert!(services == ALL && services.held());
    let _ = turn_on(&mut one, at(0, 1, 0)).expect("a good list");
    assert_eq!(one.writes, 1, "nothing to change is not written");

    one.keeps = !SOURCE_VALIDATION;
    one.control = 0;
    let services = turn_on(&mut one, at(0, 1, 0)).expect("a good list");
    assert!(!services.held(), "a bit that does not hold is not on");
    assert!(!port(at(0, 1, 0), 1, Kind::Root, services).stops());

    // Offered the least: nothing else is asked for.
    let mut one = One {
        offers: SOURCE_VALIDATION,
        control: 0,
        keeps: u16::MAX,
        writes: 0,
    };
    let services = turn_on(&mut one, at(0, 1, 0)).expect("a good list");
    assert_eq!((one.control, services.held()), (SOURCE_VALIDATION, true));
}

/// Verifies: L.iommu.122
#[test]
fn a_switch_s_port_that_does_not_stop_turns_what_is_below_it_alone() {
    let (_, mut ports) = machine();
    for function in [at(0, 0, 0), at(1, 0, 0), at(4, 0, 0), at(5, 0, 0)] {
        assert!(!turned(function, &ports), "{function}");
    }
    // Two functions of one device, and a root port without the services, are
    // not a switch's doing.
    assert!(!turned(at(4, 0, 1), &ports));
    ports[0].services = NONE;
    assert!(!turned(at(1, 0, 0), &ports));
    // The upstream port offers none, as ever; each service of the downstream
    // port is needed.
    for missing in [
        SOURCE_VALIDATION,
        REQUEST_REDIRECT,
        COMPLETION_REDIRECT,
        UPSTREAM_FORWARDING,
    ] {
        ports[3].services = Services {
            offered: WANTED,
            on: WANTED & !missing,
        };
        assert!(turned(at(4, 0, 0), &ports), "{missing:#x}");
        assert!(!turned(at(5, 0, 0), &ports), "{missing:#x}");
    }
}

/// Verifies: L.iommu.122
#[test]
fn a_port_far_above_a_shared_bus_two_bridges_of_one_and_a_loop_turn() {
    let (_, mut ports) = machine();
    // A second switch below the first one's port at 03:00.0.
    ports.push(port(at(4, 0, 0), 6, Kind::Upstream, NONE));
    ports.push(port(at(6, 0, 0), 7, Kind::Downstream, ALL));
    assert!(!turned(at(7, 0, 0), &ports));
    ports[3].services = NONE;
    assert!(turned(at(7, 0, 0), &ports));

    let (_, mut ports) = machine();
    ports.push(port(at(5, 0, 0), 8, Kind::Other, NONE));
    assert!(turned(at(8, 1, 0), &ports));
    ports.push(port(at(0, 3, 0), 1, Kind::Root, ALL));
    assert!(turned(at(1, 0, 0), &ports));
    let ring = [
        port(at(2, 0, 0), 1, Kind::Root, ALL),
        port(at(1, 0, 0), 2, Kind::Root, ALL),
    ];
    assert!(turned(at(1, 0, 0), &ring));
}

/// Verifies: L.iommu.122
#[test]
fn a_function_beside_a_switch_s_own_ports_is_turned() {
    let (_, ports) = machine();
    // 03:00.0 and its neighbour are downstream ports; 03:05.0 is not one.
    assert!(!turned(at(3, 0, 0), &ports));
    assert!(turned(at(3, 5, 0), &ports));
}

/// Verifies: L.iommu.122
#[test]
fn a_bridge_without_numbers_is_above_nothing() {
    let (_, mut ports) = machine();
    ports.push(port(at(0, 4, 0), 0, Kind::Other, NONE));
    assert!(!turned(at(0, 0, 0), &ports));
    assert!(!turned(at(1, 0, 0), &ports));
}
