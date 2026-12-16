pub use super::common::Env;
use crate::{
    ffi::{OsStr, OsString},
    io,
    sync::Mutex,
};
static ENV: Mutex<Vec<(OsString, OsString)>> = Mutex::new(Vec::new());
pub fn env() -> Env {
    Env::new(ENV.lock().unwrap().clone())
}
pub fn getenv(key: &OsStr) -> Option<OsString> {
    ENV.lock()
        .unwrap()
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}
pub unsafe fn setenv(key: &OsStr, value: &OsStr) -> io::Result<()> {
    let mut vars = ENV.lock().unwrap();
    if let Some((_, v)) = vars.iter_mut().find(|(k, _)| k == key) {
        *v = value.to_owned()
    } else {
        vars.push((key.to_owned(), value.to_owned()))
    }
    Ok(())
}
pub unsafe fn unsetenv(key: &OsStr) -> io::Result<()> {
    ENV.lock().unwrap().retain(|(k, _)| k != key);
    Ok(())
}
