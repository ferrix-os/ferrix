"""Private lab kernel adapter. Use only on the opt-in lab disk profile."""
import os
from pathlib import Path
src=Path(os.environ["W"])/"volume/fx/src/kernel/src/discovery/appliance.rs"
out=Path(os.environ["FX"])/"src/kernel/src/discovery/appliance.rs"
s=src.read_text().replace('if threaded{(64,256,12,80)}','if threaded{(256,2048,96,80)}')
assert 'if threaded{(256,2048,96,80)}' in s
s=s.replace('impl NativeApp {','''fn split_mode()->bool{
    volume_mode() && option_env!("FERRIX_STARLING_STORE")==Some("1") &&
    mm::with_initrd(|a|[b"starling-block-v1".as_slice(),b"starling-runtime",b"starling-counter"]
        .iter().all(|n|ferrix_cpio::file_named(a,n).is_some())).unwrap_or(false)
}
impl NativeApp {
    fn counter(status:&Endpoint)->Result<Self,&'static str>{
        use crate::object::quota::Resource;
        let owner=job::root().new_child_as(true,true).map_err(|_|"counter job")?;
        if !owner.set_limit(Resource::Memory,4*1024*1024)
            || !owner.set_limit(Resource::Objects,32)
            || !owner.set_limit(Resource::Tasks,2)
            || !owner.set_bandwidth(10_000_000,100_000_000) {return Err("counter limits")}
        let (client,boot)=Endpoint::pair().map_err(|_|"counter endpoint")?;
        let service=Service::start_in(b"starling-counter",boot,Arc::clone(&owner))?;
        let counter=Self{service,_owner:owner};
        send(status,b"FX-APP01",Object::Channel(client),Rights::READ|Rights::WRITE|Rights::WAIT)?;
        crate::println!("  native   isolated counter started");
        Ok(counter)
    }
''')
s=s.replace('            b"FX-APP01",','            if split_mode(){b"FX-CHAT1"}else{b"FX-APP01"},')
s=s.replace('    let mut app = NativeApp::optional(&status,volume.as_ref());','''    let split=split_mode();
    let mut counter=if split {Some(NativeApp::counter(&status)?)}else{None};
    let mut app=NativeApp::optional(&status,volume.as_ref());
    let mut reattach=false;''')
s=s.replace('        logger.poll(now, &status, events.as_ref(), maintenance);','''        if counter.as_ref().is_some_and(|c|c.service.process.core().is_terminated()){
            crate::println!("  native   counter stopped");
            counter=None;
        }
        // Only reattach to a live replacement web after the previous
        // sessions have lost all handles. Never restart a failed driver.
        if reattach && app.is_none() && counter.is_none() && !services[1].process.core().is_terminated(){
            counter=NativeApp::counter(&status).ok();
            if counter.is_some() && volume.is_some(){app=NativeApp::optional(&status,volume.as_ref());}
            reattach=false;
        }
        logger.poll(now, &status, events.as_ref(), maintenance);''')
s=s.replace('            if let Some((replacement, reports)) =','''            if split{
                for child in [app.as_ref(),counter.as_ref()].into_iter().flatten(){
                    child.service.process.kill(job::KILLED_STATUS);
                }
            }
            if let Some((replacement, reports)) =''')
s=s.replace('                drop(app.take());\n                app = NativeApp::optional(&status,volume.as_ref());','''                if split{reattach=true;}else{
                    drop(app.take());
                    app = NativeApp::optional(&status,volume.as_ref());
                }''')
assert 'reattach=true;' in s and 'b"FX-CHAT1"' in s
out.write_text(s)
