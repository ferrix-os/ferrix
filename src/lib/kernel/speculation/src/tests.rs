extern crate std;

use super::*;

const WORKAROUNDS: [Workaround; 3] = [
    Workaround::Required,
    Workaround::NotRequired,
    Workaround::Silent,
];

/// Every input there is: two words of the core's own, three of firmware's.
#[test]
fn every_input_is_in_exactly_the_state_the_text_gives_it() {
    for own_word in [false, true] {
        for workaround in WORKAROUNDS {
            let state = cover(Said {
                own_word,
                workaround,
            });
            let expected = match (own_word, workaround) {
                (true, _) => Cover::UnaffectedOwn,
                (false, Workaround::Required) => Cover::Issues,
                (false, Workaround::NotRequired) => Cover::UnaffectedFirmware,
                (false, Workaround::Silent) => Cover::Neither,
            };
            assert_eq!(state, expected, "{own_word} {workaround:?}");
        }
    }
}

/// The stop: only the third state, and that one always.
#[test]
fn only_neither_stops() {
    assert!(Cover::Issues.starts());
    assert!(Cover::UnaffectedOwn.starts());
    assert!(Cover::UnaffectedFirmware.starts());
    assert!(!Cover::Neither.starts());
}

/// Unknown is never unaffected: a core with no word of its own and nothing said
/// about its workaround does not start, on either architecture.
#[test]
fn a_core_nothing_vouches_for_does_not_start() {
    let silent = Said {
        own_word: false,
        workaround: Workaround::Silent,
    };
    assert_eq!(cover(silent), Cover::Neither);
    assert!(!cover(silent).starts());
}

/// x86-64's half (ledger 10312 J4): the processor has no word of its own that is
/// taken, so a core with `IBPB` issues the barrier and one without it is the stop
/// (BACKLOG, "`max` without IBPB").
#[test]
fn x86_64_starts_with_ibpb_and_not_without() {
    let x86_64 = |ibpb: bool| Said {
        own_word: false,
        workaround: if ibpb {
            Workaround::Required
        } else {
            Workaround::Silent
        },
    };
    assert_eq!(cover(x86_64(true)), Cover::Issues);
    assert_eq!(cover(x86_64(false)), Cover::Neither);
    assert!(!cover(x86_64(false)).starts());
}

/// AArch64's cores as the rows meet them: QEMU's Neoverse N1 reads `CSV2`; its
/// default Cortex-A72 has none and no firmware workaround.
#[test]
fn the_rows_models_are_in_the_states_the_sweep_names() {
    let neoverse_n1 = Said {
        own_word: true,
        workaround: Workaround::Silent,
    };
    let cortex_a72 = Said {
        own_word: false,
        workaround: Workaround::Silent,
    };
    assert_eq!(cover(neoverse_n1), Cover::UnaffectedOwn);
    assert_eq!(cover(cortex_a72), Cover::Neither);
}
