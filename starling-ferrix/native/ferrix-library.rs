//! Ferrix resolves only image-linked native libraries. No host dynamic loader.
//! The application registers a table generated at link time. Entries live
//! for the process lifetime, as required by abi_stable's leaked roots.
use crate::Error;
use std::{ffi::OsStr,marker::PhantomData,ops::Deref,path::Path,sync::Mutex};
use std::collections::BTreeMap;

pub type Resolver=fn(&[u8])->Option<*const ()>;
static LIBS:Mutex<BTreeMap<&'static str,Resolver>>=Mutex::new(BTreeMap::new());

/// # Safety
/// All returned pointers must be valid static exports of the registered image
/// and have the exact types declared by its ABI.
pub unsafe fn register_ferrix_library(path:&'static str,resolve:Resolver)->Result<(),Error>{
    let mut libs=LIBS.lock().map_err(|_|Error::DlOpenUnknown)?;
    if !Path::new(path).is_absolute() || libs.contains_key(path) {
        return Err(Error::DlOpenUnknown)
    }
    libs.insert(path,resolve);
    Ok(())
}
#[derive(Debug)]
pub struct Library(Resolver);
impl Library{
    /// # Safety
    /// The caller must enforce the module ABI and initialization rules.
    pub unsafe fn new<T:AsRef<OsStr>>(path:T)->Result<Self,Error>{
        let name=path.as_ref().to_str().ok_or(Error::DlOpenUnknown)?;
        LIBS.lock().map_err(|_|Error::DlOpenUnknown)?.get(name).copied()
            .map(Self).ok_or(Error::DlOpenUnknown)
    }
    /// # Safety
    /// T must be a pointer of the exact type of this exported symbol.
    pub unsafe fn get<T>(&self,name:&[u8])->Result<Symbol<'_,T>,Error>{
        if std::mem::size_of::<T>()!=std::mem::size_of::<*const ()>(){return Err(Error::IncompatibleSize)}
        let name=name.strip_suffix(&[0]).unwrap_or(name);
        if name.is_empty() || name.contains(&0){return Err(Error::DlSymUnknown)}
        let ptr=(self.0)(name).filter(|x|!x.is_null()).ok_or(Error::DlSymUnknown)?;
        // SAFETY: size and null checked above, symbol type is the caller's obligation.
        Ok(Symbol(unsafe{std::mem::transmute_copy(&ptr)},PhantomData))
    }
}
pub struct Symbol<'a,T>(T,PhantomData<&'a Library>);
impl<T> Deref for Symbol<'_,T>{type Target=T;fn deref(&self)->&T{&self.0}}
