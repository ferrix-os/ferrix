use crate::sync::{LazyLock, Mutex, OnceLock, RwLock};
use crate::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[test]
fn channels_take_formatted_lines_at_different_levels() {
    use crate::sys::{Stream, WRITTEN};
    crate::print!("hello ");
    crate::println!("{}", 42);
    crate::eprintln!("check {}", 43);
    let lines = WRITTEN.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|(s, line)| *s == Stream::Out && line == "hello 42")
    );
    assert!(
        lines
            .iter()
            .any(|(s, line)| *s == Stream::Err && line == "check 43")
    );
}

#[test]
fn writes_are_exclusive_and_reads_are_shared() {
    let lock = RwLock::new(1);
    let a = lock.read().unwrap();
    assert_eq!(*a, *lock.try_read().unwrap());
    assert!(lock.try_write().is_err());
    drop(a);
    *lock.write().unwrap() = 2;
    assert_eq!(lock.into_inner().unwrap(), 2);
    let lock = Mutex::new(());
    let _held = lock.lock().unwrap();
    assert!(lock.try_lock().is_err());
}

#[test]
fn a_racing_initializer_wins_once() {
    let cell = OnceLock::new();
    let times = Mutex::new(0);
    host::thread::scope(|scope| {
        for _ in 0..8 {
            let _ = scope.spawn(|| {
                assert_eq!(
                    *cell.get_or_init(|| {
                        *times.lock().unwrap() += 1;
                        1234
                    }),
                    1234
                );
            });
        }
    });
    assert_eq!(times.into_inner().unwrap(), 1);
    assert_eq!(cell.set(1), Err(1));
    assert_eq!(cell.into_inner(), Some(1234));
    let lazy = LazyLock::new(|| 456);
    assert_eq!(*lazy, 456);
    assert_eq!(LazyLock::into_inner(lazy).ok(), Some(456));
}

#[test]
fn monotonic_time_is_available_but_tls_time_is_not() {
    let now = Instant::now();
    crate::thread::sleep(Duration::from_millis(1));
    assert!(now.elapsed() >= Duration::from_millis(1));
    let later = now + Duration::from_secs(3);
    assert_eq!(now - later, Duration::ZERO);
    assert_eq!(now.checked_duration_since(later), None);
    assert!(SystemTime::now().duration_since(UNIX_EPOCH).is_err());
    assert_eq!(
        UNIX_EPOCH.duration_since(UNIX_EPOCH).unwrap(),
        Duration::ZERO
    );
}

#[test]
fn key_logs_cannot_be_enabled_by_the_environment() {
    assert!(crate::env::var_os("SSLKEYLOGFILE").is_none());
    let result = crate::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("test");
    assert_eq!(
        result.unwrap_err().kind(),
        crate::io::ErrorKind::Unsupported
    );
}
