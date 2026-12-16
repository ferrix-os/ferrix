from pathlib import Path
import os,shutil
root=Path(os.environ["W"])
reg=next((Path.home()/'.cargo/registry/src').glob('*/tokio-1.54.1')).parent
for name,version in [('tokio','1.54.1'),('socket2','0.6.5')]:
    shutil.copytree(reg/f'{name}-{version}',name,dirs_exist_ok=True)
shutil.copyfile(root/'ferrix-socket2.rs','socket2/src/lib.rs')
tcp=Path('tokio/src/net/tcp/socket.rs')
s=tcp.read_text()
for sig,body in [('pub async fn connect(self, addr: SocketAddr)', '''self.inner.connect(&addr.into())?;
        TcpStream::connect_mio(mio::net::TcpStream::from_std(self.inner.into())).await'''),
        ('pub fn listen(self, backlog: u32)', '''let listener=self.inner.ferrix_listen()?;
        let _=backlog;
        TcpListener::new(mio::net::TcpListener::from_std(listener))'''),
        ('pub fn from_std_stream(std_stream:', 'Self{inner:std_stream.into()}')]:
    i=s.index('{',s.index(sig))
    j=s.index('\n    }',i)
    s=s[:i+1]+'\n        '+body+s[j:]
tcp.write_text(s)
for file,ty in [('tcp/stream','TcpStream'),('tcp/listener','TcpListener'),('udp','UdpSocket')]:
    p=Path('mio/src/net/'+file+'.rs')
    with p.open('a') as f:f.write('\nimpl '+ty+'{#[doc(hidden)] pub fn ferrix_ref(&self)->&std::net::'+ty+'{&self.inner}}\n')
    p=Path('tokio/src/net/'+file+'.rs')
    with p.open('a') as f:f.write('\nimpl socket2::AsSocket for '+ty+'''{
        fn fx_id(&self)->u64{socket2::AsSocket::fx_id(self.io.ferrix_ref())}
        fn fx_udp(&self)->io::Result<&std::net::UdpSocket>{socket2::AsSocket::fx_udp(self.io.ferrix_ref())}
    }
''')

for file in ('tcp/stream','tcp/listener','udp'):
    p=Path('tokio/src/net/'+file+'.rs')
    s=p.read_text()
    i=s.index('{',s.index('pub fn into_std(self)'))
    j=s.index('\n    }',i)
    s=s[:i+1]+'\n        self.io.into_inner().map(Into::into)'+s[j:]
    p.write_text(s.replace('#[cfg(not(windows))]\nmod sys {','#[cfg(unix)]\nmod sys {'))
tcp.write_text(tcp.read_text().replace('#[cfg(not(windows))]\nuse std::os::fd','#[cfg(unix)]\nuse std::os::fd'))
signal=Path('tokio/src/signal/ctrl_c.rs')
signal.write_text(signal.read_text().replace('os_impl::ctrl_c()?.recv().await;', '''let mut rx=SHUTDOWN.subscribe();
    if !*rx.borrow_and_update() {
        rx.changed().await.map_err(|_|io::ErrorKind::BrokenPipe)?;
    }''')+'''
static SHUTDOWN: std::sync::LazyLock<crate::sync::watch::Sender<bool>> =
    std::sync::LazyLock::new(||crate::sync::watch::channel(false).0);
/// Notify signal listeners when the native supervisor requests a drain.
pub fn ferrix_shutdown(){SHUTDOWN.send_replace(true);}
''')
signal=Path('tokio/src/signal/mod.rs')
signal.write_text(signal.read_text().replace('pub use ctrl_c::ctrl_c;', 'pub use ctrl_c::{ctrl_c, ferrix_shutdown};'))

p=Path('tokio/src/process/mod.rs')
p.write_text(p.read_text().replace('mod kill;', '#[path="ferrix.rs"]\nmod imp;\nmod kill;'))
shutil.copyfile(root/'ferrix-process.rs','tokio/src/process/ferrix.rs')
p=Path('tokio/src/io/blocking.rs')
with p.open('a') as f:f.write('\n#[cfg(feature="process")] impl<T> Blocking<T>{pub(crate) fn ferrix_take(self)->Option<T>{self.inner}}\n')
shutil.copytree(reg/'quinn-udp-0.5.16','quinn-udp',dirs_exist_ok=True)
p=Path('quinn-udp/src/lib.rs')
with p.open('a') as f:f.write("""
impl<'a, S:socket2::AsSocket> From<&'a S> for UdpSockRef<'a> {
    fn from(socket:&'a S)->Self{Self(socket.into())}
}
""")
p=Path('quinn-udp/src/fallback.rs')
s=p.read_text().replace('&socket2::SockAddr::from(transmit.destination),\n    )','&socket2::SockAddr::from(transmit.destination),\n    ).map(|_|())')
p.write_text(s)

shutil.copytree(reg/'tonic-0.14.6','tonic',dirs_exist_ok=True)
p=Path('tonic/src/transport/channel/uds_connector.rs')
p.write_text(p.read_text().replace('target_os = "windows"','any(target_os = "windows",target_os = "none")').replace('uds connections are not allowed on windows','no Unix domain socket transport on this platform'))
