// The generated component interfaces share the upstream synchronous
// ResourceTable implementations for streams and polling.
pub fn add_to_linker_sync<T:WasiView>(linker:&mut wasmtime::component::Linker<T>)->Result<()>{
    wasmtime_wasi_io::bindings::wasi::io::error::add_to_linker::<T,HasIo>(linker,|t|t.ctx().table)?;
    bindings::sync::io::poll::add_to_linker::<T,HasIo>(linker,|t|t.ctx().table)?;
    bindings::sync::io::streams::add_to_linker::<T,HasIo>(linker,|t|t.ctx().table)?;
    bindings::sync::cli::environment::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::exit::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::stdin::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::stdout::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::stderr::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::terminal_input::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::terminal_output::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::terminal_stdin::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::terminal_stdout::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::cli::terminal_stderr::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::clocks::monotonic_clock::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::clocks::wall_clock::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::filesystem::types::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::filesystem::preopens::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::random::random::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::random::insecure::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::random::insecure_seed::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::network::add_to_linker::<T,HasCtx>(linker,&Default::default(),|t|t.ctx())?;
    bindings::sync::sockets::instance_network::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::udp::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::udp_create_socket::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::tcp::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::tcp_create_socket::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    bindings::sync::sockets::ip_name_lookup::add_to_linker::<T,HasCtx>(linker,|t|t.ctx())?;
    Ok(())
}

use wasmtime_wasi_io::{poll::{Pollable,subscribe},streams::{InputStream,OutputStream,DynInputStream,DynOutputStream}};
struct Console(bool);
#[async_trait::async_trait]
impl Pollable for Console { async fn ready(&mut self){} }
impl InputStream for Console{
 fn read(&mut self,_:usize)->StreamResult<bytes::Bytes>{Err(StreamError::Closed)}
}
impl OutputStream for Console{
 fn write(&mut self,b:bytes::Bytes)->StreamResult<()>{
    if self.0{use std::io::Write;std::io::stderr().write_all(&b).map_err(|_|StreamError::Closed)?;}
    Ok(())
 }
 fn flush(&mut self)->StreamResult<()>{Ok(())}
 fn check_write(&mut self)->StreamResult<usize>{Ok(4096)}
}
struct Deadline(Instant);
#[async_trait::async_trait]
impl Pollable for Deadline {
 async fn ready(&mut self){tokio::time::sleep_until(self.0.into()).await}
}
impl WasiCtxView<'_>{
 fn timer(&mut self,base:Instant,nanos:u64)->Result<Resource<wasmtime_wasi_io::poll::DynPollable>>{
    let Some(end)=base.checked_add(Duration::from_nanos(nanos)) else{wasmtime::bail!("timer overflow")};
    let d=self.table.push(Deadline(end))?;
    Ok(subscribe(self.table,d)?)
 }
}
fn entropy(len:u64)->Result<Vec<u8>>{
 if len>1024*1024{wasmtime::bail!("random request exceeds sandbox limit")}
 let mut bytes=vec![0;len as usize];rand::fill(&mut bytes[..]);Ok(bytes)
}
#[allow(unused_variables)] mod cli_environment{use super::bindings::sync::cli::environment::*;
impl Host for super::WasiCtxView<'_>{
fn get_environment( &mut self, ) -> wasmtime::Result< Vec<( String, String, )>, >{Ok(vec![])}
fn get_arguments( &mut self, ) -> wasmtime::Result< Vec<String>, >{Ok(vec![])}
fn initial_cwd( &mut self, ) -> wasmtime::Result<Option<String>>{Ok(None)}
}
}
#[allow(unused_variables)] mod cli_exit{use super::bindings::sync::cli::exit::*;
impl Host for super::WasiCtxView<'_>{
fn exit(&mut self, status: Result<(), ()>) -> wasmtime::Result<()>{wasmtime::bail!("plugin requested exit")}
fn exit_with_code(&mut self, status_code: u8) -> wasmtime::Result<()>{wasmtime::bail!("plugin requested exit")}
}
}
#[allow(unused_variables)] mod cli_stdin{use super::bindings::sync::cli::stdin::*;
impl Host for super::WasiCtxView<'_>{
fn get_stdin( &mut self, ) -> wasmtime::Result<wasmtime::component::Resource<InputStream>>{Ok(self.table.push(Box::new(super::Console(false)) as super::DynInputStream)?)}
}
}
#[allow(unused_variables)] mod cli_stdout{use super::bindings::sync::cli::stdout::*;
impl Host for super::WasiCtxView<'_>{
fn get_stdout( &mut self, ) -> wasmtime::Result<wasmtime::component::Resource<OutputStream>>{Ok(self.table.push(Box::new(super::Console(false)) as super::DynOutputStream)?)}
}
}
#[allow(unused_variables)] mod cli_stderr{use super::bindings::sync::cli::stderr::*;
impl Host for super::WasiCtxView<'_>{
fn get_stderr( &mut self, ) -> wasmtime::Result<wasmtime::component::Resource<OutputStream>>{Ok(self.table.push(Box::new(super::Console(self.ctx.stderr)) as super::DynOutputStream)?)}
}
}
#[allow(unused_variables)] mod cli_terminal_input{use super::bindings::sync::cli::terminal_input::*;
impl HostTerminalInput for super::WasiCtxView<'_>{
fn drop( &mut self, rep: wasmtime::component::Resource<TerminalInput>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
}
}
#[allow(unused_variables)] mod cli_terminal_output{use super::bindings::sync::cli::terminal_output::*;
impl HostTerminalOutput for super::WasiCtxView<'_>{
fn drop( &mut self, rep: wasmtime::component::Resource<TerminalOutput>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
}
}
#[allow(unused_variables)] mod cli_terminal_stdin{use super::bindings::sync::cli::terminal_stdin::*;
impl Host for super::WasiCtxView<'_>{
fn get_terminal_stdin( &mut self, ) -> wasmtime::Result<Option<wasmtime::component::Resource<TerminalInput>>>{Ok(None)}
}
}
#[allow(unused_variables)] mod cli_terminal_stdout{use super::bindings::sync::cli::terminal_stdout::*;
impl Host for super::WasiCtxView<'_>{
fn get_terminal_stdout( &mut self, ) -> wasmtime::Result<Option<wasmtime::component::Resource<TerminalOutput>>>{Ok(None)}
}
}
#[allow(unused_variables)] mod cli_terminal_stderr{use super::bindings::sync::cli::terminal_stderr::*;
impl Host for super::WasiCtxView<'_>{
fn get_terminal_stderr( &mut self, ) -> wasmtime::Result<Option<wasmtime::component::Resource<TerminalOutput>>>{Ok(None)}
}
}
#[allow(unused_variables)] mod clocks_monotonic_clock{use super::bindings::sync::clocks::monotonic_clock::*;
impl Host for super::WasiCtxView<'_>{
fn now(&mut self) -> wasmtime::Result<Instant>{Ok(self.ctx.start.elapsed().as_nanos() as u64)}
fn resolution(&mut self) -> wasmtime::Result<Duration>{Ok(1)}
fn subscribe_instant( &mut self, when: Instant, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{self.timer(self.ctx.start,when)}
fn subscribe_duration( &mut self, when: Duration, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{self.timer(std::time::Instant::now(),when)}
}
}
#[allow(unused_variables)] mod clocks_wall_clock{use super::bindings::sync::clocks::wall_clock::*;
impl Host for super::WasiCtxView<'_>{
fn now(&mut self) -> wasmtime::Result<Datetime>{let t=super::SystemTime::now().duration_since(super::UNIX_EPOCH)?;Ok(Datetime{seconds:t.as_secs(),nanoseconds:t.subsec_nanos()})}
fn resolution(&mut self) -> wasmtime::Result<Datetime>{Ok(Datetime{seconds:1,nanoseconds:0})}
}
}
#[allow(unused_variables)] mod filesystem_types{use super::bindings::sync::filesystem::types::*;
impl HostDescriptor for super::WasiCtxView<'_>{
fn read_via_stream( &mut self, self_: wasmtime::component::Resource<Descriptor>, offset: Filesize, ) -> wasmtime::Result<Result<wasmtime::component::Resource<InputStream>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn write_via_stream( &mut self, self_: wasmtime::component::Resource<Descriptor>, offset: Filesize, ) -> wasmtime::Result<Result<wasmtime::component::Resource<OutputStream>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn append_via_stream( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<wasmtime::component::Resource<OutputStream>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn advise( &mut self, self_: wasmtime::component::Resource<Descriptor>, offset: Filesize, length: Filesize, advice: Advice, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn sync_data( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn get_flags( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<DescriptorFlags, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn get_type( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<DescriptorType, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_size( &mut self, self_: wasmtime::component::Resource<Descriptor>, size: Filesize, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_times( &mut self, self_: wasmtime::component::Resource<Descriptor>, data_access_timestamp: NewTimestamp, data_modification_timestamp: NewTimestamp, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn read( &mut self, self_: wasmtime::component::Resource<Descriptor>, length: Filesize, offset: Filesize, ) -> wasmtime::Result< Result<(Vec<u8>, bool), ErrorCode>, >{wasmtime::bail!("unavailable sandbox resource")}
fn write( &mut self, self_: wasmtime::component::Resource<Descriptor>, buffer: Vec<u8>, offset: Filesize, ) -> wasmtime::Result<Result<Filesize, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn read_directory( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result< Result<wasmtime::component::Resource<DirectoryEntryStream>, ErrorCode>, >{wasmtime::bail!("unavailable sandbox resource")}
fn sync( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn create_directory_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn stat( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<DescriptorStat, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn stat_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path_flags: PathFlags, path: String, ) -> wasmtime::Result<Result<DescriptorStat, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_times_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path_flags: PathFlags, path: String, data_access_timestamp: NewTimestamp, data_modification_timestamp: NewTimestamp, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn link_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, old_path_flags: PathFlags, old_path: String, new_descriptor: wasmtime::component::Resource<Descriptor>, new_path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn open_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path_flags: PathFlags, path: String, open_flags: OpenFlags, flags: DescriptorFlags, ) -> wasmtime::Result<Result<wasmtime::component::Resource<Descriptor>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn readlink_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path: String, ) -> wasmtime::Result<Result<String, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn remove_directory_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn rename_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, old_path: String, new_descriptor: wasmtime::component::Resource<Descriptor>, new_path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn symlink_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, old_path: String, new_path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn unlink_file_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path: String, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn is_same_object( &mut self, self_: wasmtime::component::Resource<Descriptor>, other: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<bool>{wasmtime::bail!("unavailable sandbox resource")}
fn metadata_hash( &mut self, self_: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<Result<MetadataHashValue, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn metadata_hash_at( &mut self, self_: wasmtime::component::Resource<Descriptor>, path_flags: PathFlags, path: String, ) -> wasmtime::Result<Result<MetadataHashValue, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<Descriptor>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl HostDirectoryEntryStream for super::WasiCtxView<'_>{
fn read_directory_entry( &mut self, self_: wasmtime::component::Resource<DirectoryEntryStream>, ) -> wasmtime::Result<Result<Option<DirectoryEntry>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<DirectoryEntryStream>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
fn filesystem_error_code( &mut self, err: wasmtime::component::Resource<Error>, ) -> wasmtime::Result<Option<ErrorCode>>{Ok(None)}
}
}
#[allow(unused_variables)] mod filesystem_preopens{use super::bindings::sync::filesystem::preopens::*;
impl Host for super::WasiCtxView<'_>{
fn get_directories( &mut self, ) -> wasmtime::Result< Vec<( wasmtime::component::Resource<Descriptor>, String, )>, >{Ok(vec![])}
}
}
#[allow(unused_variables)] mod random_random{use super::bindings::sync::random::random::*;
impl Host for super::WasiCtxView<'_>{
fn get_random_bytes( &mut self, len: u64, ) -> wasmtime::Result<Vec<u8>>{super::entropy(len)}
fn get_random_u64(&mut self) -> wasmtime::Result<u64>{Ok(rand::random())}
}
}
#[allow(unused_variables)] mod random_insecure{use super::bindings::sync::random::insecure::*;
impl Host for super::WasiCtxView<'_>{
fn get_insecure_random_bytes( &mut self, len: u64, ) -> wasmtime::Result<Vec<u8>>{super::entropy(len)}
fn get_insecure_random_u64(&mut self) -> wasmtime::Result<u64>{Ok(rand::random())}
}
}
#[allow(unused_variables)] mod random_insecure_seed{use super::bindings::sync::random::insecure_seed::*;
impl Host for super::WasiCtxView<'_>{
fn insecure_seed(&mut self) -> wasmtime::Result<(u64, u64)>{Ok(self.ctx.seed)}
}
}
#[allow(unused_variables)] mod sockets_network{use super::bindings::sync::sockets::network::*;
impl HostNetwork for super::WasiCtxView<'_>{
fn drop( &mut self, rep: wasmtime::component::Resource<Network>, ) -> wasmtime::Result<()>{self.table.delete(rep)?;Ok(())}
}
impl Host for super::WasiCtxView<'_>{
fn network_error_code( &mut self, err: wasmtime::component::Resource<Error>, ) -> wasmtime::Result<Option<ErrorCode>>{Ok(None)}
}
}
#[allow(unused_variables)] mod sockets_instance_network{use super::bindings::sync::sockets::instance_network::*;
impl Host for super::WasiCtxView<'_>{
fn instance_network( &mut self, ) -> wasmtime::Result<wasmtime::component::Resource<Network>>{Ok(self.table.push(crate::NoNetwork)?)}
}
}
#[allow(unused_variables)] mod sockets_udp{use super::bindings::sync::sockets::udp::*;
impl HostUdpSocket for super::WasiCtxView<'_>{
fn start_bind( &mut self, self_: wasmtime::component::Resource<UdpSocket>, network: wasmtime::component::Resource<Network>, local_address: IpSocketAddress, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn finish_bind( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn stream( &mut self, self_: wasmtime::component::Resource<UdpSocket>, remote_address: Option<IpSocketAddress>, ) -> wasmtime::Result< Result< ( wasmtime::component::Resource<IncomingDatagramStream>, wasmtime::component::Resource<OutgoingDatagramStream>, ), ErrorCode, >, >{wasmtime::bail!("unavailable sandbox resource")}
fn local_address( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<IpSocketAddress, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn remote_address( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<IpSocketAddress, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn address_family( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<IpAddressFamily>{wasmtime::bail!("unavailable sandbox resource")}
fn unicast_hop_limit( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<u8, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_unicast_hop_limit( &mut self, self_: wasmtime::component::Resource<UdpSocket>, value: u8, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn receive_buffer_size( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_receive_buffer_size( &mut self, self_: wasmtime::component::Resource<UdpSocket>, value: u64, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn send_buffer_size( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_send_buffer_size( &mut self, self_: wasmtime::component::Resource<UdpSocket>, value: u64, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn subscribe( &mut self, self_: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<UdpSocket>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl HostIncomingDatagramStream for super::WasiCtxView<'_>{
fn receive( &mut self, self_: wasmtime::component::Resource<IncomingDatagramStream>, max_results: u64, ) -> wasmtime::Result< Result<Vec<IncomingDatagram>, ErrorCode>, >{wasmtime::bail!("unavailable sandbox resource")}
fn subscribe( &mut self, self_: wasmtime::component::Resource<IncomingDatagramStream>, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<IncomingDatagramStream>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl HostOutgoingDatagramStream for super::WasiCtxView<'_>{
fn check_send( &mut self, self_: wasmtime::component::Resource<OutgoingDatagramStream>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn send( &mut self, self_: wasmtime::component::Resource<OutgoingDatagramStream>, datagrams: Vec<OutgoingDatagram>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn subscribe( &mut self, self_: wasmtime::component::Resource<OutgoingDatagramStream>, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<OutgoingDatagramStream>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
}
}
#[allow(unused_variables)] mod sockets_udp_create_socket{use super::bindings::sync::sockets::udp_create_socket::*;
impl Host for super::WasiCtxView<'_>{
fn create_udp_socket( &mut self, address_family: IpAddressFamily, ) -> wasmtime::Result<Result<wasmtime::component::Resource<UdpSocket>, ErrorCode>>{Ok(Err(ErrorCode::AccessDenied))}
}
}
#[allow(unused_variables)] mod sockets_tcp{use super::bindings::sync::sockets::tcp::*;
impl HostTcpSocket for super::WasiCtxView<'_>{
fn start_bind( &mut self, self_: wasmtime::component::Resource<TcpSocket>, network: wasmtime::component::Resource<Network>, local_address: IpSocketAddress, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn finish_bind( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn start_connect( &mut self, self_: wasmtime::component::Resource<TcpSocket>, network: wasmtime::component::Resource<Network>, remote_address: IpSocketAddress, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn finish_connect( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result< Result< ( wasmtime::component::Resource<InputStream>, wasmtime::component::Resource<OutputStream>, ), ErrorCode, >, >{wasmtime::bail!("unavailable sandbox resource")}
fn start_listen( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn finish_listen( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn accept( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result< Result< ( wasmtime::component::Resource<TcpSocket>, wasmtime::component::Resource<InputStream>, wasmtime::component::Resource<OutputStream>, ), ErrorCode, >, >{wasmtime::bail!("unavailable sandbox resource")}
fn local_address( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<IpSocketAddress, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn remote_address( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<IpSocketAddress, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn is_listening( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<bool>{wasmtime::bail!("unavailable sandbox resource")}
fn address_family( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<IpAddressFamily>{wasmtime::bail!("unavailable sandbox resource")}
fn set_listen_backlog_size( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: u64, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn keep_alive_enabled( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<bool, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_keep_alive_enabled( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: bool, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn keep_alive_idle_time( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<Duration, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_keep_alive_idle_time( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: Duration, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn keep_alive_interval( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<Duration, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_keep_alive_interval( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: Duration, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn keep_alive_count( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<u32, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_keep_alive_count( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: u32, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn hop_limit( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<u8, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_hop_limit( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: u8, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn receive_buffer_size( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_receive_buffer_size( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: u64, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn send_buffer_size( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<Result<u64, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn set_send_buffer_size( &mut self, self_: wasmtime::component::Resource<TcpSocket>, value: u64, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn subscribe( &mut self, self_: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{wasmtime::bail!("unavailable sandbox resource")}
fn shutdown( &mut self, self_: wasmtime::component::Resource<TcpSocket>, shutdown_type: ShutdownType, ) -> wasmtime::Result<Result<(), ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<TcpSocket>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
}
}
#[allow(unused_variables)] mod sockets_tcp_create_socket{use super::bindings::sync::sockets::tcp_create_socket::*;
impl Host for super::WasiCtxView<'_>{
fn create_tcp_socket( &mut self, address_family: IpAddressFamily, ) -> wasmtime::Result<Result<wasmtime::component::Resource<TcpSocket>, ErrorCode>>{Ok(Err(ErrorCode::AccessDenied))}
}
}
#[allow(unused_variables)] mod sockets_ip_name_lookup{use super::bindings::sync::sockets::ip_name_lookup::*;
impl HostResolveAddressStream for super::WasiCtxView<'_>{
fn resolve_next_address( &mut self, self_: wasmtime::component::Resource<ResolveAddressStream>, ) -> wasmtime::Result<Result<Option<IpAddress>, ErrorCode>>{wasmtime::bail!("unavailable sandbox resource")}
fn subscribe( &mut self, self_: wasmtime::component::Resource<ResolveAddressStream>, ) -> wasmtime::Result<wasmtime::component::Resource<Pollable>>{wasmtime::bail!("unavailable sandbox resource")}
fn drop( &mut self, rep: wasmtime::component::Resource<ResolveAddressStream>, ) -> wasmtime::Result<()>{wasmtime::bail!("unavailable sandbox resource")}
}
impl Host for super::WasiCtxView<'_>{
fn resolve_addresses( &mut self, network: wasmtime::component::Resource<Network>, name: String, ) -> wasmtime::Result< Result<wasmtime::component::Resource<ResolveAddressStream>, ErrorCode>, >{Ok(Err(ErrorCode::AccessDenied))}
}
}
