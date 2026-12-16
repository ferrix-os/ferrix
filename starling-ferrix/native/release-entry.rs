
mod volume;
mod wire;
use std::cell::Cell;
thread_local! {
    static VM_SLOTS: [Cell<*mut u8>;2] = const { [const { Cell::new(std::ptr::null_mut()) };2] };
    static ERRNO: Cell<i32> = const { Cell::new(0) };
}
#[unsafe(no_mangle)]
extern "C" fn wasmtime_tls_get(slot: usize) -> *mut u8 {
    VM_SLOTS.with(|slots| slots[slot].get())
}
#[unsafe(no_mangle)]
extern "C" fn wasmtime_tls_set(slot: usize, value: *mut u8) {
    VM_SLOTS.with(|slots| slots[slot].set(value));
}
#[unsafe(no_mangle)]
extern "C" fn __errno_location() -> *mut i32 {
    ERRNO.with(Cell::as_ptr)
}
unsafe extern "C" { fn fx_sqlite_setup() -> i32; }
ferrix_rt::entry!(ferrix_entry);
fn ferrix_entry(bootstrap: ferrix_rt::Bootstrap) -> i32 {
    ferrix_pal::set_args(&["starling", "--all-in-one","--config","/server.toml"]);
    let Some(link) = bootstrap else {return 1};
    let mut tag = [0;16];
    let mut handles = [ferrix_rt::native::Handle::INVALID];
    let Ok(received) = link.read(&mut tag,&mut handles) else {return 2};
    let link = std::sync::Arc::new(link);
    if received.bytes != 8 || received.handles!=1 || &tag[..8]!=b"FX-DB002" || handles[0]==ferrix_rt::native::Handle::INVALID{return 3}
    volume::attach(handles[0]);
    unsafe extern "C" {fn fx_admin_present()->i32;}
    // An unprovisioned volume cannot open the Mumble listener.
    if unsafe{fx_sqlite_setup()}!=0 || unsafe{fx_admin_present()}!=1{return 4}
    let data=std::path::Path::new("starling-data");
    if starling_crypto::identity::load_or_generate(&data.join("cert.pem"),&data.join("key.pem")).is_err(){return 5}
    install_bundled();
    if std::fs::create_dir_all("/tmp").is_err(){return 6}
    if wire::start(link.clone(),([0,0,0,0],64738).into()).is_err(){return 7}
    let Ok(worker)=std::thread::Builder::new().name("starling".into()).stack_size(2*1024*1024)
        .spawn(||main()==ExitCode::SUCCESS) else{return 8};
    // Keep external sessions gated until a verified local session completes
    // authentication and receives the channel tree, crypt setup and ServerSync.
    while !worker.is_finished(){
        std::thread::sleep(std::time::Duration::from_secs(4));
        let Ok(tcp)=std::net::TcpStream::connect(std::net::SocketAddr::from(([127,0,0,1],64738))) else{continue};
        if check_gateway(tcp).is_ok(){
            if link.write(&[7,206,0,0,0]).is_err(){return 9}
            break
        }
    }
    if worker.join().unwrap_or(false){0}else{10}
}
#[unsafe(no_mangle)]
extern "C" fn fx_abort() -> ! { ferrix_rt::exit(114) }

// AWS-LC multiplexes all of its per-thread state through one key.
type Destructor = unsafe extern "C" fn(*mut u8);
static CRYPTO_KEY: std::sync::OnceLock<Option<Destructor>> = std::sync::OnceLock::new();
struct CryptoState(Cell<*mut u8>);
impl Drop for CryptoState {
    fn drop(&mut self) {
        let p = self.0.replace(std::ptr::null_mut());
        if !p.is_null() {
            if let Some(Some(f)) = CRYPTO_KEY.get() { unsafe { f(p) }; }
        }
    }
}
thread_local! {
    static CRYPTO_STATE: CryptoState = const { CryptoState(Cell::new(std::ptr::null_mut())) };
}
#[unsafe(no_mangle)]
unsafe extern "C" fn pthread_key_create(key:*mut u32, destructor:Option<Destructor>)->i32 {
    if CRYPTO_KEY.set(destructor).is_err(){return 11}
    unsafe {key.write(1)};
    0
}
#[unsafe(no_mangle)]
extern "C" fn pthread_getspecific(key:u32)->*mut u8 {
    if key!=1 {return std::ptr::null_mut()}
    CRYPTO_STATE.try_with(|v|v.0.get()).unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
extern "C" fn pthread_setspecific(key:u32,p:*mut u8)->i32 {
    if key!=1 {return 22}
    CRYPTO_STATE.try_with(|v|{v.0.set(p);0}).unwrap_or(22)
}

// No secrets or raw log records cross the counter or web channels.
#[unsafe(no_mangle)]
extern "C" fn fx_console(_p:*const u8,_n:usize){}
include!("gateway-ready.rs");
include!("bundled.rs");
