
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
    let mark = |stage| { let _ = link.write(&[7,stage,0,0,0]); };
    let _=CONSOLE.set(link.clone());
    mark(91);
    if received.bytes != 8 || &tag[..8] != b"FX-DB002" || handles[0] == ferrix_rt::native::Handle::INVALID {return 3}
    volume::attach(handles[0]);
    mark(92);
    if unsafe {fx_sqlite_setup()} != 0 {return 4}
    mark(93);
    let diagnostic = link.clone();
    std::panic::set_hook(Box::new(move |info|{
        let _ = diagnostic.write(&[7,97,0,0,0]);
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(loc)=info.location(){
            for b in loc.line().to_le_bytes(){let _=diagnostic.write(&[7,b,0,0,0]);}
            for &b in loc.file().as_bytes().iter().rev().take(32){let _=diagnostic.write(&[7,b,0,0,0]);}
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }));
    if let Err(e)=check_files(&mark) {
        mark(113);
        mark(match e.kind(){io::ErrorKind::NotFound=>114,io::ErrorKind::Unsupported=>115,_=>116});
        std::thread::sleep(std::time::Duration::from_secs(2));
        return 8;
    }
    // Gateway, directory and operator share the default server identity.
    // Finish first creation before any service can see half the pair.
    let data=std::path::Path::new("starling-data");
    starling_crypto::identity::load_or_generate(&data.join("cert.pem"),&data.join("key.pem")).unwrap();
    install_bundled();
    mark(200);
    if wire::start(link.clone(),([0,0,0,0],64738).into()).is_err(){return 5}
    std::fs::create_dir_all("/tmp").unwrap();
    mark(94);
    // The Rust all-in-one main builds the runtime on its calling stack.
    let ready=link.clone();
    let result=std::thread::Builder::new().name("starling".into()).stack_size(2*1024*1024)
        .spawn(move || {
            let _=ready.write(&[7,98,0,0,0]);
            if option_env!("FX_TEST_ADMIN")==Some("1") { lab_admin(); }
            let success=main()==ExitCode::SUCCESS;
            let _=ready.write(&[7,if success {95}else{96},0,0,0]);
            std::thread::sleep(std::time::Duration::from_millis(300));
            success
        });
    match result {
        Ok(worker)=>{
            for attempt in 0..6 {
                std::thread::sleep(std::time::Duration::from_secs(if attempt==0{1}else{4}));
                if worker.is_finished(){mark(100);break}
                match std::net::TcpStream::connect(std::net::SocketAddr::from(([127,0,0,1],64738))) {
                    Ok(tcp)=>{mark(102);if probe(tcp,&mark).is_err(){mark(207)}else{break}}
                    Err(_)=>mark(101)
                }
            }
            let report=EVENTS.lock().unwrap().clone();
            if std::fs::write("/.diagnostics",report).is_ok(){mark(118)}
            if worker.join().unwrap_or(false) {0} else {6}
        },
        Err(_)=>{mark(99);7}
    }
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
fn check_files(mark:&impl Fn(u8))->io::Result<()>{
    use std::{fs, path::Path};
    let root=Path::new("/.ferrix-lab");
    let file=root.join("saved");
    mark(120);if file.try_exists()? {
        if fs::read(&file)? != b"native\0state" || fs::read_dir(root)?.count()!=1{
            return Err(io::Error::other("recovery"));
        }
        fs::remove_dir_all(root)?;
        mark(112);
    }else{
        mark(121);fs::create_dir_all(root)?;
        mark(122);fs::write(&file,b"old")?;
        let temp=root.join("new");
        mark(123);fs::write(&temp,b"native\0state")?;
        mark(124);fs::rename(&temp,&file)?;
        mark(125);if fs::read(&file)?!=b"native\0state"{return Err(io::Error::other("readback"))}
        mark(111);
    }
    Ok(())
}
// Send only allowlisted event identifiers. The first-run banner may
// contain credentials, so never forward raw standard output to the relay.
static CONSOLE:std::sync::OnceLock<std::sync::Arc<ferrix_rt::native::channel::Channel<ferrix_rt::Kernel>>>=std::sync::OnceLock::new();
static EVENTS:std::sync::Mutex<Vec<u8>>=std::sync::Mutex::new(Vec::new());
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_console(p:*const u8,n:usize){
    if CONSOLE.get().is_none(){return}
    let msg=unsafe{std::slice::from_raw_parts(p,n)};
    if let Ok(text)=std::str::from_utf8(msg){
        const TERMS:&str="error warn failed gateway config database connection pool timed out while waiting for an open connect to not available address bind invalid resource unavailable temporary temporarily busy permissions permission denied os sql sqlite code file directory create new failed operation unsupported service no such disk locked full server account missing table data migration version mismatch incompatible protocol url thread user userdata text metadata channels permissions moderation voice ban pchat friends push audit onboarding social plugins operator files invites server-config health tls tls13 certificate generation io transport key private memory limit worker panic unsupported unable access mode read only writing WAL journal mode set pragma path timeout overloaded inproc http network socket too many tasks closed channel internal not enough space syntax transaction statement executing returned by backend storage unavailable driver installed exhausted cancelled canceled returned timeout out busy resources spawn unexpected end locked blocking interrupted aborted queue system limit would refused crashed worker exited pool acquire protocol sqlite3 threads I/O temporary insufficient internal filesystem required backend transaction schema write read timed task any requested native error unrecognized scheme response status grpc unknown broken pipe refused tls listener users port";
        let mut events=EVENTS.lock().unwrap();
        if events.len()<16384{
            for token in text.split(|c:char|!c.is_ascii_alphanumeric()&&c!='-'){
                if !token.is_empty()&&(TERMS.split_whitespace().any(|w|token.eq_ignore_ascii_case(w))||token.parse::<u8>().is_ok()){
                    events.extend_from_slice(token.as_bytes());events.push(b' ');
                }
            }
            if text.contains('\n'){events.push(b'\n');}
        }
    }
}
include!("mumble-probe.rs");
// KVM fixture only. Never print or bake a credential into an image.
fn lab_admin(){
    use std::{fs,path::Path};
    let file=Path::new("/.lab-login");
    if file.exists(){return}
    let mut random=[0u8;24];
    unsafe extern "C"{fn fx_random(p:*mut u8,n:usize);}
    unsafe{fx_random(random.as_mut_ptr(),random.len())}
    let password:String=random.iter().map(|b|format!("{b:02x}")).collect();
    let args=["set-superuser-password".to_owned(),password.clone(),"--config".to_owned(),"/server.toml".to_owned()];
    starling::run(&args).unwrap();
    fs::write(file,password).unwrap();
}
include!("bundled.rs");
