from pathlib import Path
import shutil
src=Path('tree/src/user/apps/ferrgate/deploy/bios/src')
dst=Path('relay')/src
s=(src/'voice.rs').read_text()
s='''//! Opaque TCP and UDP forwarding. Starling owns Mumble TLS and its identity.
use super::{Arc,BTreeMap,Net,Read,Vec,Wire,vec,TlsConnection};
use ferrgate_tls::conn::Phase;
'''+s[s.index('use alloc::boxed'):]
s=s.replace('use ferrgate_tls::conn::Phase;', '',1)
s=s[:s.index('pub fn configure')]+s[s.index('struct Peer'):]
s=s.replace('    tls: TlsConnection,','    tls: Option<TlsConnection>,')
s=s.replace('    link: Wire,','    link: Wire,\n    ready: bool,').replace('            link,','            link,\n            ready:false,')
s=s.replace('        cfg: &Arc<rustls::ServerConfig>,','        cfg: Option<&Arc<rustls::ServerConfig>>,').replace('if c.peer.v6','if !self.ready || c.peer.v6')
a=s.index('        let Ok(tls)')
b=s.index('            return false;',s.index('        if !post',a))
s=s[:a]+'''        let tls=if c.listener==DOC {
            let Some(cfg)=cfg else{return false};
            let mut cfg=(**cfg).clone();
            cfg.alpn_protocols=vec![b"http/1.1".to_vec()];
            let Ok(tls)=TlsConnection::new(Arc::new(cfg)) else{return false};
            Some(tls)
        }else{None};
        let mut addr=[0;6];
        addr[..4].copy_from_slice(&c.peer.address[..4]);
        addr[4..].copy_from_slice(&c.peer.port.to_be_bytes());
        if !post(&self.link,c.connection,if tls.is_some(){8}else{2},&addr) {
'''+s[b:]
s=s.replace('if buf[0] == 4 {','''if buf[0]==7 && m.bytes==5 {
                if buf[1]==206 {
                    self.ready=true;
                    let _=report.write(b"STARLING-LOGIN");
                }else if buf[1]==97 {
                    self.ready=false;
                    let _=report.write(b"STARLING-PANIC");
                }else if buf[1]==98 {let _=report.write(b"STARLING-MAIN");}
                continue;
            }
            if buf[0] == 4 {''')
a=s.index('                if buf[0] == 3')
b=s.index('        for (&id, p)',a)
s=s[:a]+'''                if buf[0]==1 && p.out.len()+m.bytes-5<=65536 {
                    if let Some(tls)=p.tls.as_mut(){
                        if tls.send(&buf[5..m.bytes]).is_err(){p.dead=true;}
                    }else{p.out.extend_from_slice(&buf[5..m.bytes]);}
                }else{p.dead=true;}
            }
        }
'''+s[b:]
a=s.index('                    p.tls.receive')
b=s.index('                Read::Empty',a)
s=s[:a]+'''                    p.deadline=t+60000;
                    if let Some(tls)=p.tls.as_mut(){
                        tls.receive(&b[..n]);
                        if matches!(tls.phase(),Phase::Open){
                            for part in tls.take_plaintext().chunks(1500){
                                if !post(&self.link,id,1,part){p.dead=true;break;}
                            }
                        }
                    }else if !post(&self.link,id,1,&b[..n]) {p.dead=true;}
                }
'''+s[b:]
s=s.replace('p.out.extend(p.tls.take_outgoing());','if let Some(tls)=p.tls.as_mut(){p.out.extend(tls.take_outgoing());p.dead|=tls.is_over();}').replace(' || p.tls.is_over()','')
s=s.replace('pub const TCP: u16 = 3;', 'pub const TCP: u16 = 3;\npub const DOC:u16=5;')
(dst/'voice.rs').write_text(s)
s=(src/'main.rs').read_text().replace('    let mut voice_config = None;','')
a=s.index('                if !voice\n')
b=s.index('                    net.close(client.connection);',a)
s=s[:a]+'''                if !voice.as_mut().is_some_and(|v| v.accept(&client,config.as_ref(),t)) {
'''+s[b:]
a=s.index('                    if cfg!(feature = "native-starling")',s.index('        if public.activation.ready.get() && config.is_none()'))
b=s.index('                    config = Some(cfg);',a)
s=s[:a]+s[b:]
s=s.replace('STARLING-READY','STARLING-RELAY')
assert 'voice_config' not in s
s=s.replace('if client.listener == voice::TCP {','if matches!(client.listener, voice::TCP | voice::DOC) {')
s=s.replace('plan.steered.push(64738);','plan.steered.extend([64738,64740]);')
anchor=s.index('        ]);',s.index('plan.steered_udp.push(64738);'))
s=s[:anchor]+'''            Listener {
                port: 64740, udp: false, max_connections: 4, max_per_address: 4,
                backlog: 4, idle: 60000,
            },
'''+s[anchor:]
(dst/'main.rs').write_text(s)
p=dst/'voice.rs'
s=p.read_text()
a=s.index('    pub fn attach(')
b=s.index('        let mut memory',a)
s=s[:a]+'''    pub fn attach(link:Wire)->Option<Self>{
'''+s[b:]
s=s.replace('        counter.write_with(b"FX-CHAT1", [other.into_owned()]).ok()?;','')
assert 'counter' not in s
p.write_text(s)
p=dst/'main.rs'
s=p.read_text()
a=s.index('                            let counter = Wire::from_owned(owned);')
b=s.index('                            if voice.is_some()',a)
s=s[:a]+'''                            public.native.attach(Wire::from_owned(owned));
                            continue;
                        }
                        if cfg!(feature="native-starling") && m.bytes==8 && &sample[..8]==b"FX-CHAT1" {
                            voice=voice::Voice::attach(Wire::from_owned(owned));
'''+s[b:]
p.write_text(s)

p=dst/'voice.rs'
s=p.read_text().replace('&& !self.peers.is_empty()', '&& self.ready')
p.write_text(s)

# A web request's 15-second sweep must not close sockets owned by the
# Mumble and Live Doc relay. Preserve the plan's dedicated idle policy.
net=Path('tree/src/user/apps/ferrgate/proc/net/src/lib.rs')
base=net.read_text()
needle='                let quiet = clock.saturating_sub(record.active);'
assert base.count(needle)==1
base=base.replace(needle,needle+"""
                if let Some(listener)=self.plan.listeners.get(record.listener)
                    && !listener.udp && matches!(listener.port,64738|64740) {
                    return quiet>=listener.idle;
                }""")
(Path('relay')/net).write_text(base)
