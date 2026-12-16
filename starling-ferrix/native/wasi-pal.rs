//! WASI Preview 2 for the Ferrix application sandbox.
//! No inherited descriptors, environment, arguments, or network authority.
pub use wasmtime::component::ResourceTable;
use wasmtime::component::{Resource,HasData};
use wasmtime::Result;
use std::time::{Instant,Duration,SystemTime,UNIX_EPOCH};

pub struct WasiCtx{
    start:Instant,
    stderr:bool,
    seed:(u64,u64),
}
#[derive(Default)]
pub struct WasiCtxBuilder{stderr:bool}
impl WasiCtxBuilder{
    pub fn new()->Self{Self::default()}
    pub fn inherit_stderr(&mut self)->&mut Self{self.stderr=true;self}
    pub fn build(&mut self)->WasiCtx{
        WasiCtx{start:Instant::now(),stderr:self.stderr,seed:rand::random()}
    }
}
pub struct WasiCtxView<'a>{
    pub ctx:&'a mut WasiCtx,
    pub table:&'a mut ResourceTable,
}
pub trait WasiView:Send{
    fn ctx(&mut self)->WasiCtxView<'_>;
}
pub mod p2{
    use super::*;
    pub use wasmtime_wasi_io::streams::{StreamError,StreamResult};
    pub mod bindings{
        pub mod sync{
            use wasmtime_wasi_io::streams::StreamError;
            wasmtime::component::bindgen!({
                path:"src/p2/wit",
                world:"wasi:cli/command",
                imports:{default:trappable},
                trappable_error_type:{"wasi:io/streams.stream-error"=>StreamError},
                with:{
                    "wasi:sockets/network.network":crate::NoNetwork,
                    "wasi:io/error":wasmtime_wasi_io::bindings::wasi::io::error,
                    "wasi:io/poll.pollable":wasmtime_wasi_io::poll::DynPollable,
                    "wasi:io/streams.input-stream":wasmtime_wasi_io::streams::DynInputStream,
                    "wasi:io/streams.output-stream":wasmtime_wasi_io::streams::DynOutputStream,
                },
                require_store_data_send:true,
            });
            pub use wasi::*;
        }
    }
    #[path="host/io.rs"] mod io_host;
    mod poll;
    struct HasIo;
    impl HasData for HasIo{type Data<'a>=&'a mut ResourceTable;}
    struct HasCtx;
    impl HasData for HasCtx{type Data<'a>=WasiCtxView<'a>;}
    include!("sandbox.rs");
}
mod runtime;

pub struct NoNetwork;
