use super::*;

type Max = Grants<true, true>;
type Hybrid = Grants<false, false>;

/// The console's input, as the machine's own partition has it.
const CONSOLE_TO_PASS_ON: Rights =
    Rights(Rights::READ.0 | Rights::DUPLICATE.0 | Rights::TRANSFER.0);

#[test]
fn neither_root_nor_unknown_can_be_granted() {
    for object in [BootObject::RootJob, BootObject::Unsupported] {
        assert!(
            Max::MANAGER
                .judge([(object, Rights::JOB.0)].into_iter())
                .is_err()
        );
    }
    assert!(
        Max::MANAGER
            .judge([(BootObject::Job, Rights::JOB.0)].into_iter())
            .is_ok()
    );
}

#[test]
fn exact_rights_and_counts() {
    let console = (BootObject::Console, CONSOLE_TO_PASS_ON.0);
    assert!(LINUXD.judge([console].into_iter()).is_ok());
    assert!(FURTHER.judge([console].into_iter()).is_err());
    assert!(LINUXD.judge([console, console].into_iter()).is_err());
    assert!(
        LINUXD
            .judge([(BootObject::Console, Rights::READ.0 | Rights::WRITE.0)].into_iter())
            .is_err()
    );
    assert!(
        LINUXD
            .judge([(BootObject::Vmo, Rights::READ.0)].into_iter())
            .is_err()
    );
}

/// Verifies: L.object.450
#[test]
fn the_machines_partition_alone_may_hand_on_its_log_and_console() {
    let log = |rights: Rights| (BootObject::DebugLog, rights.0);
    let console = |rights: Rights| (BootObject::Console, rights.0);
    assert!(LINUXD.judge([log(LOG_TO_PASS_ON)].into_iter()).is_ok());
    assert!(LINUXD.judge([log(Rights::WRITE)].into_iter()).is_err());
    assert!(FURTHER.judge([log(Rights::WRITE)].into_iter()).is_ok());
    assert!(FURTHER.judge([log(LOG_TO_PASS_ON)].into_iter()).is_err());
    for rights in [Rights::READ, CONSOLE_TO_PASS_ON] {
        assert!(FURTHER.judge([console(rights)].into_iter()).is_err());
    }
    for lent in [Rights::DUPLICATE, Rights::TRANSFER] {
        assert!(
            LINUXD.of(Held::DebugLog).contains(lent) && LINUXD.of(Held::Console).contains(lent)
        );
    }
}

#[test]
fn channel_limits_are_role_specific() {
    let channel = (BootObject::Channel, Rights::CHANNEL.0);
    assert!(LINUXD.judge([channel; 4].into_iter()).is_ok());
    assert!(LINUXD.judge([channel; 5].into_iter()).is_err());
    assert!(FURTHER.judge([channel; 2].into_iter()).is_err());
    assert!(
        Max::MANAGER
            .judge([channel; MANAGER_CHANNELS].into_iter())
            .is_ok()
    );
    assert!(
        Max::MANAGER
            .judge([channel; MANAGER_CHANNELS + 1].into_iter())
            .is_err()
    );
}

/// The most images a unit is handed, and the most channel ends it holds, every link of a
/// description, are the description's bounds.
#[test]
fn a_units_counts_are_the_descriptions_bounds() {
    let most = |is: fn(&Held) -> bool| {
        let row = SERVICE.0.iter().find(|row| is(&row.held));
        row.map(|row| row.most)
    };
    let images = most(|held| matches!(held, Held::Image));
    assert_eq!(images, Some(ferrix_partition_desc::MAX_HANDED));
    let ends = most(|held| matches!(held, Held::Channel));
    assert_eq!(ends, Some(ferrix_partition_desc::MAX_LINKS));
}

#[test]
fn binding_and_reserve_follow_independent_kernel_modes() {
    for (row, bind, reserve) in [
        (Max::DEVMGR, true, true),
        (Hybrid::DEVMGR, false, false),
        (Grants::<true, false>::DEVMGR, true, false),
        (Grants::<false, true>::DEVMGR, false, true),
    ] {
        assert!(!row.of(Held::DeviceGiven).contains(Rights::BIND_DOMAIN));
        assert_eq!(row.of(Held::DeviceKept).contains(Rights::BIND_DOMAIN), bind);
        assert_eq!(row.of(Held::Job).contains(Rights::RESERVE), reserve);
    }
    assert_eq!(
        Max::MANAGER.of(Held::DeviceKept),
        Max::DEVMGR.of(Held::DeviceKept)
    );
}
