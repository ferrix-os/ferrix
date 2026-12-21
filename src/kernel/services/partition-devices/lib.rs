//! BA.3 device assignment for safety partitions.
#![no_std]
#![forbid(unsafe_code)]

use ferrix_kernel_interfaces::{DeviceRequest, PartitionDevices};

/// The linked device selection policy.
#[derive(Debug)]
pub struct Assignment;

impl PartitionDevices for Assignment {
    fn select<T>(
        request: DeviceRequest,
        nodes: &[T],
        is_tpm: impl Fn(&T) -> bool,
        pci: impl Fn(&T) -> Option<(u32, u32)>,
        reaches_memory: impl Fn(&T) -> bool,
        translated: impl Fn(&T) -> bool,
        below_root: impl Fn(&T) -> bool,
    ) -> Result<&T, &'static str> {
        let (wanted, ids) = match request {
            DeviceRequest::Tpm { names_a_place } => {
                if names_a_place {
                    return Err("a TPM's record names a place: the TPM2 table says where it is");
                }
                return nodes
                    .iter()
                    .find(|node| is_tpm(node))
                    .ok_or("the description names a TPM and the machine has no CRB TPM node");
            }
            DeviceRequest::Unsupported => {
                return Err("a device-tree device: its closure is not read yet, so it is refused");
            }
            DeviceRequest::Pci { location, ids } => (location, ids),
        };
        let node = nodes
            .iter()
            .find(|node| pci(node) == Some((wanted, ids)))
            .ok_or("a device matches no node")?;
        if reaches_memory(node) && !translated(node) {
            return Err(
                "a device with no domain of its own: its DMA, or its requester id, is shared",
            );
        }
        // Any other function on its bus can reach it peer to peer below the bridge, where no
        // translation stands, ACS or not, and a slot's functions may share a requester id:
        // refused, not read. Across root ports the root complex decides, AoU-45.
        if nodes.iter().any(|other| {
            pci(other)
                .is_some_and(|(location, _)| location >> 8 == wanted >> 8 && location != wanted)
        }) {
            return Err("a function that shares its bus with another");
        }
        // Inside a switch peer traffic can turn below translation from another bus.
        if !below_root(node) {
            return Err("a device not directly below a root port");
        }
        Ok(node)
    }
}

#[cfg(test)]
mod assignment_check;
