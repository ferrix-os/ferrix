from pathlib import Path
import os,shutil
root=Path(os.environ["W"])
reg=next((Path.home()/'.cargo/registry/src').glob('*/mio-1.2.2'))
dst=Path('mio')
shutil.copytree(reg,dst,dirs_exist_ok=True)
def patch(file,old,new):
    p=dst/'src'/file
    s=p.read_text()
    assert old in s,(file,old)
    p.write_text(s.replace(old,new,1))
def append(file,code):
    with (dst/'src'/file).open('a') as f:f.write('\n'+code+'\n')
def body(file,signature,code):
    p=dst/'src'/file
    s=p.read_text()
    i=s.index('{',s.index(signature)+len(signature))
    j=s.index('\n    }',i)
    p.write_text(s[:i+1]+'\n'+code+s[j:])
p=dst/'src/lib.rs'
p.write_text('#![feature(ferrix_net)]\n'+p.read_text())
append('sys/mod.rs','mod ferrix; pub(crate) use self::ferrix::*;')
shutil.copyfile(root/'ferrix-mio.rs',dst/'src/sys/ferrix.rs')
for ty,func in [('TcpListener','listener'),('TcpStream','stream'),('UdpSocket','udp')]:
    append('io_source.rs',"""impl event::Source for IoSource<std::net::TYPE>{
        fn register(&mut self, r:&Registry,t:Token,i:Interest)->io::Result<()>{
            r.selector().add(std::net::ferrix::FUNC(&self.inner),t,i,false)
        }
        fn reregister(&mut self,r:&Registry,t:Token,i:Interest)->io::Result<()>{
            r.selector().add(std::net::ferrix::FUNC(&self.inner),t,i,true)
        }
        fn deregister(&mut self,r:&Registry)->io::Result<()>{
            r.selector().remove(std::net::ferrix::FUNC(&self.inner))
        }
    }""".replace('TYPE',ty).replace('FUNC',func))
for name,op,ty,imports in [('listener','bind','TcpListener','bind, listen, new_for_addr'),('stream','connect','TcpStream','connect, new_for_addr')]:
    file='net/tcp/'+name+'.rs'
    patch(file,'use crate::sys::tcp::{'+imports+'};','use std::net as ferrix_std;')
    body(file,'pub fn '+op+'(addr: SocketAddr)',f'        let s=ferrix_std::{ty}::{op}(addr)?;s.set_nonblocking(true)?;Ok(Self::from_std(s))')

for file,ty,arg in [('tcp/listener','TcpListener','listener'),('tcp/stream','TcpStream','stream'),('udp','UdpSocket','socket')]:
    body('net/'+file+'.rs','impl From<'+ty+'> for net::'+ty+' {\n    fn from(',f'        {arg}.inner.into_inner()')
