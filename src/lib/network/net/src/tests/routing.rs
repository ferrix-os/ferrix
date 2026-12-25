//! The routing table: which route a destination takes, and in what order.

use crate::addr::{IpAddress, IpCidr, Ipv4, Ipv6};
use crate::iface::{Address, Interface};
use crate::route::{Origin, Route, Routes};
use crate::stack::{Config, Stack};

/// A route to a prefix by an interface, with a metric.
fn route(prefix: [u8; 4], len: u8, interface: u32, metric: u32) -> Route {
    Route {
        destination: IpCidr::new(IpAddress::V4(Ipv4::new(prefix)), len),
        gateway: None,
        interface,
        metric,
        origin: Origin::Static,
    }
}

#[test]
fn the_longest_prefix_wins() {
    let mut routes = Routes::new();
    routes.add(route([0, 0, 0, 0], 0, 1, 0));
    routes.add(route([10, 0, 0, 0], 8, 2, 0));
    routes.add(route([10, 1, 0, 0], 16, 3, 0));

    let hop = routes
        .lookup(IpAddress::V4(Ipv4::new([10, 1, 2, 3])))
        .expect("a default route matches everything");
    assert_eq!(hop.interface, 3);

    let hop = routes
        .lookup(IpAddress::V4(Ipv4::new([10, 9, 9, 9])))
        .expect("the eight-bit prefix matches");
    assert_eq!(hop.interface, 2);

    let hop = routes
        .lookup(IpAddress::V4(Ipv4::new([8, 8, 8, 8])))
        .expect("the default route matches");
    assert_eq!(hop.interface, 1);
}

#[test]
fn among_equal_prefixes_the_lowest_metric_wins() {
    let mut routes = Routes::new();
    routes.add(route([0, 0, 0, 0], 0, 1, 200));
    routes.add(route([0, 0, 0, 0], 0, 2, 50));
    let hop = routes
        .lookup(IpAddress::V4(Ipv4::new([1, 1, 1, 1])))
        .expect("there is a default route");
    assert_eq!(hop.interface, 2);
}

#[test]
fn a_gateway_is_what_gets_resolved_rather_than_the_destination() {
    let mut routes = Routes::new();
    let gateway = IpAddress::V4(Ipv4::new([10, 0, 0, 254]));
    routes.add(Route {
        destination: IpCidr::new(IpAddress::V4(Ipv4::UNSPECIFIED), 0),
        gateway: Some(gateway),
        interface: 2,
        metric: 0,
        origin: Origin::Static,
    });
    let hop = routes
        .lookup(IpAddress::V4(Ipv4::new([93, 184, 216, 34])))
        .expect("the default route matches");
    assert_eq!(hop.address, gateway);
    assert!(!hop.on_link);
}

#[test]
fn an_on_link_route_resolves_the_destination_itself() {
    let mut routes = Routes::new();
    routes.add(route([10, 0, 0, 0], 24, 2, 0));
    let destination = IpAddress::V4(Ipv4::new([10, 0, 0, 7]));
    let hop = routes.lookup(destination).expect("the prefix matches");
    assert_eq!(hop.address, destination);
    assert!(hop.on_link);
}

#[test]
fn a_route_that_was_removed_no_longer_matches() {
    let mut routes = Routes::new();
    routes.add(route([10, 0, 0, 0], 8, 2, 0));
    let prefix = IpCidr::new(IpAddress::V4(Ipv4::new([10, 0, 0, 0])), 8);
    assert!(routes.remove(prefix, 2, None));
    assert!(
        routes
            .lookup(IpAddress::V4(Ipv4::new([10, 1, 1, 1])))
            .is_none()
    );
    assert!(!routes.remove(prefix, 2, None));
}

#[test]
fn taking_an_interface_down_takes_its_routes_with_it() {
    let mut routes = Routes::new();
    routes.add(route([10, 0, 0, 0], 8, 2, 0));
    routes.add(route([192, 168, 0, 0], 16, 3, 0));
    routes.remove_interface(2);
    assert!(
        routes
            .lookup(IpAddress::V4(Ipv4::new([10, 1, 1, 1])))
            .is_none()
    );
    assert!(
        routes
            .lookup(IpAddress::V4(Ipv4::new([192, 168, 1, 1])))
            .is_some()
    );
}

#[test]
fn the_two_families_do_not_route_each_other() {
    let mut routes = Routes::new();
    routes.add(route([0, 0, 0, 0], 0, 1, 0));
    assert!(routes.lookup(IpAddress::V6(Ipv6::LOOPBACK)).is_none());
}

#[test]
fn a_delete_matches_what_it_names_and_takes_one_route() {
    let mut routes = Routes::new();
    let default = IpCidr::new(IpAddress::V4(Ipv4::UNSPECIFIED), 0);
    let mut by_gateway = route([0, 0, 0, 0], 0, 2, 0);
    by_gateway.gateway = Some(IpAddress::V4(Ipv4::new([10, 0, 2, 2])));
    routes.add(by_gateway);
    routes.add(route([0, 0, 0, 0], 0, 3, 100));

    assert!(
        !routes.remove_matching(default, Some(9), None, None),
        "an interface that no default route goes by matches nothing"
    );
    assert!(
        routes.remove_matching(default, None, None, None),
        "a destination alone matches a default route"
    );
    assert_eq!(
        routes
            .lookup(IpAddress::V4(Ipv4::new([192, 0, 2, 1])))
            .map(|hop| hop.interface),
        Some(3),
        "and only one was taken, the first"
    );
    assert!(routes.remove_matching(default, None, None, Some(100)));
    assert!(
        !routes.remove_matching(default, None, None, None),
        "with both gone there is nothing left to match"
    );
}

#[test]
fn an_address_that_leaves_takes_the_routes_of_its_family_alone() {
    let four = IpAddress::V4(Ipv4::new([10, 0, 2, 15]));
    let six = |last| {
        IpAddress::V6(Ipv6::new([
            0x20, 1, 0xD, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, last,
        ]))
    };
    let far = [IpAddress::V4(Ipv4::new([9, 9, 9, 9])), six(9)];
    for (leaves, stays) in [(four, 1), (six(1), 0)] {
        let mut stack = Stack::new(Config::default());
        let index = stack.add_interface(Interface::ethernet(0, b"eth0", [2; 6], 1500));
        stack.set_up(index, true).unwrap();
        for (address, prefix) in [(four, 24), (six(1), 128)] {
            let cidr = IpCidr::new(address, prefix);
            stack
                .add_address(index, Address { cidr, peer: None })
                .unwrap();
        }
        for family in [
            IpAddress::V4(Ipv4::UNSPECIFIED),
            IpAddress::V6(Ipv6::UNSPECIFIED),
        ] {
            stack.routes_mut().add(Route {
                destination: IpCidr::new(family, 0),
                gateway: None,
                interface: index,
                metric: 100,
                origin: Origin::Static,
            });
        }
        stack.remove_address(index, leaves).unwrap();
        let reached = far.map(|address| stack.routes_mut().lookup(address).is_some());
        assert_eq!(reached, [stays == 0, stays == 1]);
    }
}

#[test]
fn a_default_route_by_a_link_local_router_outlives_an_ipv6_address() {
    let six = |bytes: [u8; 16]| IpAddress::V6(Ipv6::new(bytes));
    let link = six([0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    let router = six([0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    let given = six([0x20, 1, 0xD, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    let far = six([0x20, 1, 0xD, 0xB8, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9]);
    let mut stack = Stack::new(Config::default());
    let index = stack.add_interface(Interface::ethernet(0, b"eth0", [2; 6], 1500));
    stack.set_up(index, true).unwrap();
    for (address, prefix) in [(link, 64), (given, 128)] {
        let cidr = IpCidr::new(address, prefix);
        stack
            .add_address(index, Address { cidr, peer: None })
            .unwrap();
    }
    stack.routes_mut().add(Route {
        destination: IpCidr::new(IpAddress::V6(Ipv6::UNSPECIFIED), 0),
        gateway: Some(router),
        interface: index,
        metric: 100,
        origin: Origin::Static,
    });
    // As `dhcpc -6` gives up an address and takes another, the router being the same.
    stack.remove_address(index, given).unwrap();
    assert_eq!(
        stack.routes_mut().lookup(far).map(|hop| hop.address),
        Some(router)
    );
    assert!(stack.remove_address(index, given).is_err());
    stack.remove_address(index, link).unwrap();
    assert!(stack.routes_mut().lookup(far).is_none());
}
