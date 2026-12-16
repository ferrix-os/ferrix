    static JOINED:AtomicBool=AtomicBool::new(false);
    static FINISHED:AtomicBool=AtomicBool::new(false);
    static TIMEOUT:AtomicBool=AtomicBool::new(false);
    fn other(_:usize){
        let Some(s)=STORE.get() else{return};
        if fill(&s.vmo,1).is_ok(){ FINISHED.store(true,Ordering::Release); }
    }
    fn proof(v:&Arc<Vmo>)->Result<()> {
        let _worker=sched::spawn("demand probe",other,0,1024)?;
        fill(v,1)?;
        let start=crate::timer::now_nanos();
        while !FINISHED.load(Ordering::Acquire){
            if crate::timer::now_nanos().saturating_sub(start)>4_000_000_000{return Err("join");}
            sched::yield_now();
        }
        if !JOINED.load(Ordering::Acquire) || READS.load(Ordering::Acquire)!=1{return Err("duplicate transfer");}
        crate::println!("  DEMAND-TEST contention PASS");
        // Model permanent loss after supply, before the first mapping.
        let frame=v.pages.lock().frames.remove(1).ok_or("lost")?;
        let _=mm::release_frame(frame);
        fill(v,1)?;
        if !matches!(v.commit(1),Err(super::VmoError::Sealed)) || READS.load(Ordering::Acquire)!=1{return Err("resurrection");}
        crate::println!("  DEMAND-TEST loss PASS");
        let before=mm::free_frames();
        TIMEOUT.store(true,Ordering::Release);
        if fill(v,2)!=Err("ATAPI timeout"){return Err("no timeout");}
        TIMEOUT.store(false,Ordering::Release);
        if fill(v,2)!=Err("offline") || fill(v,3)!=Err("offline") || READS.load(Ordering::Acquire)!=1 ||
            v.pages.lock().frames.contains_key(&2) || mm::free_frames()<before { return Err("retry"); }
        crate::println!("  DEMAND-TEST timeout offline PASS");
        Err("DEMAND-TEST complete")
    }
