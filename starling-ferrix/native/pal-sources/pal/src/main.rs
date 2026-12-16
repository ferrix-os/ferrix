#![no_main]
use ferrix_pal as _;
use std::{
    cell::Cell,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};
thread_local! {static LOCAL:Cell<usize>=const{Cell::new(0)};}
ferrix_rt::entry!(run);
fn run(link: ferrix_rt::Bootstrap) -> i32 {
    ferrix_pal::set_args(&["starling", "--all-in-one"]);
    assert_eq!(std::env::args().nth(1).as_deref(), Some("--all-in-one"));
    unsafe { std::env::set_var("FX_TEST", "1") };
    assert_eq!(std::env::var("FX_TEST").unwrap(), "1");
    assert!(std::env::vars().any(|(k, _)| k == "FX_TEST"));
    unsafe { std::env::remove_var("FX_TEST") };
    let Some(link) = link else { return 1 };
    let mut b = [0; 16];
    let mut h = [ferrix_rt::native::Handle::INVALID];
    if link.read(&mut b, &mut h).is_err() {
        return 2;
    }
    let _ = link.write(&[7, 1, 0, 0, 0]);
    thread::sleep(Duration::from_millis(650));
    let t = Instant::now();
    let _now = SystemTime::now();
    let mut states = std::collections::HashMap::new();
    LOCAL.set(47);
    let _ = link.write(&[7, 2, 0, 0, 0]);
    for i in 1..=64 {
        let ready = Arc::new((Mutex::new(false), Condvar::new()));
        let child = ready.clone();
        let Ok(handle) = thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                assert_eq!(LOCAL.get(), 0);
                LOCAL.set(i);
                GUARD.with(|_| ());
                thread::sleep(Duration::from_millis(2));
                *child.0.lock().unwrap() = true;
                child.1.notify_one();
                LOCAL.get()
            })
        else {
            return 100 + i as i32;
        };
        let done = ready
            .1
            .wait_timeout_while(ready.0.lock().unwrap(), Duration::from_secs(2), |x| !*x)
            .unwrap();
        assert!(*done.0);
        let n = handle.join().unwrap();
        assert_eq!(i, n);
        states.insert(i, n);
        assert_eq!(LOCAL.get(), 47);
    }
    assert_eq!(states.len(), 64);
    assert!(t.elapsed() >= Duration::from_millis(32));
    assert_eq!(COUNT.load(Ordering::SeqCst), 64);
    exercise_pool();
    let _ = link.write(&[7, 3, 0, 0, 0]);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async move {
        let mut transport = ferrix_pal::transport::Transport::attach(link).unwrap();
        use ferrix_pal::transport::Event;
        while let Some(event) = transport.next().await {
            if matches!(event, Event::Stream(..) | Event::Datagram(..)) {
                transport.send(&event).await.unwrap()
            }
        }
    });
    loop {
        thread::sleep(Duration::from_secs(1))
    }
}
use std::sync::atomic::{AtomicUsize, Ordering};
static COUNT: AtomicUsize = AtomicUsize::new(0);
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        COUNT.fetch_add(1, Ordering::SeqCst);
    }
}
thread_local! {static GUARD:Guard=Guard;}
fn exercise_pool() {
    let mut a = [0u8; 512];
    let mut b = a;
    getrandom::fill(&mut a).unwrap();
    getrandom02::getrandom(&mut b).unwrap();
    assert_ne!(a, b);
    let pool = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .unwrap();
    pool.block_on(async {
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        for i in 1..=32 {
            let send = tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                send.send(i).await.unwrap();
            });
        }
        drop(tx);
        let mut sum = 0;
        while let Some(n) = rx.recv().await {
            sum += n;
        }
        assert_eq!(
            tokio::task::spawn_blocking(move || sum * 2).await.unwrap(),
            1056
        );
    });
}
