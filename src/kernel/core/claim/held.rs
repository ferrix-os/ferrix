//! The claims and numbers themselves, for the cores that serve devices in ring 0. A
//! kernel that serves none only answers [`StillServed`] for its services.

use super::*;

/// How long a quiesce waits for a core's task to let go of a device whose
/// driver has gone: the same patience the block ring gives.
pub(super) const PATIENCE_NANOS: u64 = 5_000_000_000;

/// Devices claimed through a core's control channels: each held by the
/// core's end of the channel its driver was handed.
#[derive(Debug)]
pub struct Claims {
    held: SpinLock<Vec<(Arc<DeviceNode>, Arc<Endpoint>)>>,
    released: WaitQueue,
}

impl Claims {
    /// No claim held.
    #[allow(
        clippy::new_without_default,
        reason = "a const constructor for a static; Default is not const"
    )]
    pub const fn new() -> Self {
        Self {
            held: SpinLock::new(Vec::new()),
            released: WaitQueue::new(),
        }
    }

    /// Claim `node` for the channel whose core end is `control`; `false`
    /// when it is claimed already, or when there was no memory to record the
    /// claim -- which the caller answers as it does a device in use.
    pub fn claim(&self, node: &Arc<DeviceNode>, control: &Arc<Endpoint>) -> bool {
        self.claim_up_to(node, control, 1)
    }

    /// Claim `node` for one more channel, `limit` at most at once: a USB
    /// host's driver asks the input core for a channel per keyboard or mouse
    /// behind it, all on the host's one node. `false` as [`Claims::claim`].
    ///
    /// # Which callers share a node, and why that is safe
    ///
    /// One only: the input core, for a USB host's node -- the STM32 USB
    /// host's, and a PCI function of xHCI's class (0C:03:30) -- whose
    /// `DeviceNode::input_functions` is `USB_INPUT_FUNCTIONS` (eight); every
    /// other node, and every other core, claims with a limit of one. The
    /// argument is the same for both hosts, since neither part of it depends
    /// on how the node was found. Sharing
    /// opens no DMA path (T.DMA): an input control channel carries no memory
    /// -- HELLO hands over only the driver's port and READY only the core's
    /// (`ferrix-inputctl`), so no VMO, pin or IOMMU mapping passes through
    /// it -- and every channel is made by the holder of the node's `MANAGE`
    /// handle (`native::control_channel`), which `devmgr` gives one driver,
    /// so the host controller's DMA stays that driver's own domain however
    /// many claims it holds. A core whose channel carries memory for a
    /// device's DMA must claim with a limit of one, or give each claim a
    /// domain of its own.
    pub fn claim_up_to(
        &self,
        node: &Arc<DeviceNode>,
        control: &Arc<Endpoint>,
        limit: usize,
    ) -> bool {
        let mut held = self.held.lock();
        let claims = held
            .iter()
            .filter(|(claimed, _)| Arc::ptr_eq(claimed, node))
            .count();
        if claims >= limit {
            return false;
        }
        crate::fallible::try_push(&mut held, (Arc::clone(node), Arc::clone(control))).is_ok()
    }

    /// Let `node` go, every claim of it, and wake a quiesce waiting for it.
    pub fn release(&self, node: &Arc<DeviceNode>) {
        self.held
            .lock()
            .retain(|(claimed, _)| !Arc::ptr_eq(claimed, node));
        self.released.wake_all();
    }

    /// Let go of the one claim of `node` made through `control`, leaving the
    /// node's others -- a USB host's other devices -- theirs.
    pub fn release_one(&self, node: &Arc<DeviceNode>, control: &Arc<Endpoint>) {
        self.held.lock().retain(|(claimed, through)| {
            !(Arc::ptr_eq(claimed, node) && Arc::ptr_eq(through, control))
        });
        self.released.wake_all();
    }

    /// Whether `node` is claimed through any channel.
    fn is_claimed(&self, node: &Arc<DeviceNode>) -> bool {
        self.held
            .lock()
            .iter()
            .any(|(claimed, _)| Arc::ptr_eq(claimed, node))
    }

    /// Whether a driver still holds its end of a channel `node` is claimed
    /// through.
    fn is_held_by_a_driver(&self, node: &Arc<DeviceNode>) -> bool {
        self.held.lock().iter().any(|(claimed, control)| {
            Arc::ptr_eq(claimed, node) && !control.signals().intersects(Signals::PEER_CLOSED)
        })
    }

    /// Wait until `node` is not claimed, for a quiesce: at once when it is
    /// not, bounded when every driver end it is claimed through has closed,
    /// refused while any driver still holds one. `cancelled` ends the wait
    /// early for a caller that is being terminated.
    ///
    /// # Errors
    ///
    /// [`StillServed`], as `block_ring::wait_until_unserved` answers.
    pub fn wait_until_released(
        &self,
        node: &Arc<DeviceNode>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), StillServed> {
        self.wait_within(node, cancelled, PATIENCE_NANOS)
    }

    /// [`Claims::wait_until_released`] with the patience given rather than
    /// the product's five seconds: the check proves in milliseconds what the
    /// patience's end answers.
    ///
    /// # Errors
    ///
    /// As [`Claims::wait_until_released`].
    pub fn wait_within(
        &self,
        node: &Arc<DeviceNode>,
        cancelled: &dyn Fn() -> bool,
        patience: u64,
    ) -> Result<(), StillServed> {
        let deadline = timer::now_nanos().saturating_add(patience);
        loop {
            if !self.is_claimed(node) {
                return Ok(());
            }
            if self.is_held_by_a_driver(node) {
                return Err(StillServed::ByADriver);
            }
            let released = self
                .released
                .wait_until_deadline(|| !self.is_claimed(node) || cancelled(), deadline);
            if !released || cancelled() {
                return Err(StillServed::Waiting);
            }
        }
    }
}

/// The numbers a core's nodes are published under, from `first` upwards,
/// each the lowest one nothing holds.
#[derive(Debug)]
pub struct Numbers {
    first: u32,
    taken: SpinLock<Vec<u32>>,
}

impl Numbers {
    /// Numbers from `first` up, none taken.
    pub const fn new(first: u32) -> Self {
        Self {
            first,
            taken: SpinLock::new(Vec::new()),
        }
    }

    /// The lowest number nothing holds, now held; `None` when there was no
    /// memory to hold it.
    pub fn take(&self) -> Option<u32> {
        let mut taken = self.taken.lock();
        let mut number = self.first;
        while taken.contains(&number) {
            number = number.saturating_add(1);
        }
        crate::fallible::try_push(&mut taken, number).ok()?;
        Some(number)
    }

    /// Give `number` back, for the next node to be published under.
    pub fn give_back(&self, number: u32) {
        self.taken.lock().retain(|&held| held != number);
    }
}
