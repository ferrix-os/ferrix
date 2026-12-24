use super::*;

const PCI: DeviceRequest = DeviceRequest::Pci {
    location: 0x10100,
    ids: 0xabcd1234,
};
type Node = (u32, u32);

#[test]
fn full_identity_and_segment_are_required() {
    let devices = [(0x100, 0xabcd1234), (0x10100, 0xabcd1234)];
    let select = |nodes: &[Node]| {
        Assignment::select(
            PCI,
            nodes,
            |_| false,
            |n| Some(*n),
            |_| false,
            |_| true,
            |_| Ok(()),
        )
        .copied()
    };
    assert_eq!(select(&devices), Ok((0x10100, 0xabcd1234)));
    assert!(select(&[(0x10100, 0x1234)]).is_err());
    assert!(select(&[(0x100, 0xabcd1234)]).is_err());
}

#[test]
fn refuse_dma_then_peers_then_what_does_not_keep_it_apart() {
    let nodes = [(0x10100, 0xabcd1234), (0x10101, 7)];
    let select = |nodes: &[Node], isolated| {
        Assignment::select(
            PCI,
            nodes,
            |_| false,
            |n| Some(*n),
            |_| true,
            |_| isolated,
            |_| Err("a device not directly below a root port"),
        )
        .copied()
    };
    assert_eq!(
        select(&nodes, false),
        Err("a device with no domain of its own: its DMA, or its requester id, is shared")
    );
    assert_eq!(
        select(&nodes, true),
        Err("a function that shares its bus with another")
    );
    assert_eq!(
        select(&[(0x10100, 0xabcd1234)], true),
        Err("a device not directly below a root port")
    );
}

#[test]
fn never_fall_back_to_a_second_match() {
    assert!(
        Assignment::select(
            PCI,
            &[false, true],
            |_| false,
            |_| Some((0x10100, 0xabcd1234)),
            |_| true,
            |n| *n,
            |_| Ok(()),
        )
        .is_err()
    );
}

#[test]
fn tpm_requires_firmware_location_and_present_node() {
    let select = |request, nodes: &[u8]| {
        Assignment::select(
            request,
            nodes,
            |n| *n > 0,
            |_| None,
            |_| false,
            |_| false,
            |_| Ok(()),
        )
        .copied()
    };
    let tpm = DeviceRequest::Tpm {
        names_a_place: false,
    };
    assert_eq!(select(tpm, &[0, 1, 2]), Ok(1));
    assert!(select(tpm, &[0]).is_err());
    assert!(
        select(
            DeviceRequest::Tpm {
                names_a_place: true
            },
            &[1]
        )
        .is_err()
    );
    assert!(select(DeviceRequest::Unsupported, &[1]).is_err());
}
