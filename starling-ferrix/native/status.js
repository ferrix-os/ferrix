'use strict';
const el = id => document.getElementById(id);
const show = (id, value) => { el(id).textContent = value; };
const units = ['B','KiB','MiB','GiB','TiB','PiB','EiB','ZiB','YiB'];
function bytes(n) {
  let index = 0;
  while (n >= 1024 && index < units.length - 1) {
    n /= 1024;
    index++;
  }
  const value = n.toLocaleString('en-US', {maximumFractionDigits: 1});
  return value + ' ' + units[index];
}
const fromKiB = kib => bytes(kib * 1024);
const num = n => n.toLocaleString('en-US');

const samples = [];
let last, timer, pending, paused = false;
function plot(ms) {
  samples.push(ms);
  if (samples.length > 60) samples.shift();
  const max = Math.max(...samples, 1);
  const pts = samples.map((v,i) => [714 - (samples.length - i - 1) * 12, 100 - 90 * v / max]);
  const d = 'M' + pts.join(' L');
  el('area').setAttribute('d', d + ' V110 H' + pts[0][0] + ' Z');
  el('line').setAttribute('d', d);
  for (const [k,v] of Object.entries({cx:714,cy:pts.at(-1)[1],visibility:'visible'})) el('point').setAttribute(k, v);
  show('period', samples.length + ' of 60 samples');
  show('peak', 'Peak ' + Math.round(max) + ' ms');
}
const heapHistory=[];
function diagnostics(m,dt) {
  const panel=el('diagnostics'), d=m?.diagnostics;
  panel.hidden=!d;
  if (!(dt>0) || !d) heapHistory.length=0;
  if (!d) return;
  const prior=previous?.diagnostics;
  const rate=k=>dt>0 && prior && d[k]>=prior[k] ? ((d[k]-prior[k])/dt).toFixed(2)+'/s':'—';
  const memory=bytes;
  const values=(id,pairs)=>{
    const node=el(id);
    node.replaceChildren();
    for(const [label,value] of pairs){
      const key=document.createElement('dt'),data=document.createElement('dd');
      key.textContent=label;data.textContent=value;
      node.append(key,data);
    }
  };
  const rows=(id,list)=>{
    const body=el(id);
    body.replaceChildren();
    for(const cells of list){
      const row=body.insertRow();
      for(const value of cells) row.insertCell().textContent=value;
    }
  };
  const current=[m.services.web.rssKiB*1024,d.heapLiveBytes,d.heapFreeBytes,d.heapAllocationsOutstanding];
  heapHistory.push({at:m.kernelMs,v:current});
  if(heapHistory.length>120) heapHistory.shift();
  const first=heapHistory[0], span=m.kernelMs-first.at;
  const high=Math.max(1,...heapHistory.flatMap(s=>s.v.slice(0,3)));
  for(const [i,id] of ['rssTrend','liveTrend','freeTrend'].entries()){
    const points=heapHistory.map(s=>[span?720*(s.at-first.at)/span:720,100-90*s.v[i]/high]);
    if(points.length===1)points.unshift([715,points[0][1]]);
    el(id).setAttribute('d','M'+points.join(' L'));
  }
  show('historyPeriod',Math.round(span/1000)+' s · '+heapHistory.length+' samples');
  show('heapScale','0 – '+memory(high));
  rows('memRows',['Web RSS','Requested live bytes','Reusable blocks','Live allocations'].map((label,i)=>{
    const fmt=i===3?num:memory, change=current[i]-first.v[i];
    return [label,fmt(current[i]),span?(change>0?'+':change<0?'−':'')+fmt(Math.abs(change)):'—'];
  }));
  rows('classes',d.heapFreeByClass.map((v,i)=>[memory(16*2**i),num(v/(16*2**i)),memory(v)]));
  values('allocator',[
    ['Peak live',memory(d.heapPeakBytes)],['Rounded live',memory(d.heapReservedBytes)],
    ['Rounding overhead',memory(d.heapReservedBytes-d.heapLiveBytes)],
    ['Static arena',memory(d.heapArenaBytes)],['Extra mappings',memory(d.heapMappedBytes)],
    ['Unused current tail',memory(d.heapTailBytes)],['Allocations',num(d.heapAllocations)],
    ['Allocation rate',rate('heapAllocations')],['Failed allocations',num(d.heapFailures)]
  ]);
  const count=k=>Number.isSafeInteger(d[k])?num(d[k]):'—';
  values('handshakes',[
    ['TLS starts',count('tlsStarts')],['TLS complete',count('tlsHandshakes')],['TLS failures',count('tlsFailures')],
    ['QUIC complete',count('quicHandshakes')],['QUIC errors',count('quicFailures')],['QUIC peers',count('quicPeers')],
    ['Driver wake-ups',count('netWakeups')],['Polling fallbacks',count('netPollFallbacks')],['Wake-up rate',rate('netWakeups')]
  ]);
  values('delivery',[
    ['Produced',count('logEventsProduced')],['Submitted',count('logSent')],
    ['Filtered by policy',count('logEventsFiltered')],['Sampled out',count('logEventsSampledOut')],
    ['Total excluded replies',count('logFiltered')],
    ['Budget drops',count('logBudgetDrops')],['Channel drops',count('logChannelDrops')],
    ['Buffer drops',count('logBufferDrops')],['Serial drops',num(m.serialDrops??0)]
  ]);
  el('queuePanel').hidden=!d.logQueueCapacity;
  el('receiverPanel').hidden=!d.logQueueCapacity;
  if (d.logQueueCapacity) {
    values('queue',[
      ['Queued',count('logQueueDepth')+' / '+count('logQueueCapacity')],
      ['Peak queue',count('logQueuePeak')],['Queue losses',count('logQueueDrops')],
      ['Remote admission losses',count('logRemoteDrops')],['Clipped lines',count('logClipped')]
    ]);
    values('receiver',[
      ['Received by Lode',count('logEventsReceived')],['Arrival rate',rate('logEventsReceived')],
      ['Serial filter skips',count('lodeFiltered')],['Console bytes submitted',memory(d.logBytesWritten)],
      ['Mean processing',d.logEventsReceived?(d.logProcessingUs/d.logEventsReceived).toFixed(1)+' µs':'—']
    ]);
  }
  values('dispatch',[
    ['Replies observed',count('dispatchCount')],['Mean dispatch',d.dispatchCount?num(Math.round(d.dispatchTotalUs/d.dispatchCount))+' µs':'—'],
    ['Peak dispatch',num(d.dispatchMaxUs)+' µs'],['Slow replies',count('slowReplies')],
    ['Last server error',d.last5xx?d.last5xx+' · '+Math.max(0,Math.floor((m.kernelMs-d.last5xxMs)/1000))+' s ago':'None'],
    ['Last error cause',({22:'File source unavailable',23:'Proxy route missing',24:'Proxy dispatch failed',25:'Request not implemented',26:'Metrics sample unavailable'})[d.last5xxCause]??'—'],
    ...Object.entries(d.codes5xx).map(([code,n])=>['HTTP '+code,num(n)])
  ]);
}

let previous;
function sandbox(m,cpu) {
  const panel=el('sandbox'), s=m?.services?.['native-app'], n=m?.native;
  if (!panel) return;
  panel.hidden=!s || !n;
  if (panel.hidden) return;
  const live=s.running===true;
  show('appState',live?'Running':'Stopped');
  el('appState').className=live?'live':'';
  show('appRss',fromKiB(s.rssKiB));
  show('appLimit',fromKiB(s.memoryLimitKiB));
  show('appCaps',num(s.taskLimit)+' / '+num(s.objectLimit));
  show('appCpu',live?cpu:'—');
  show('appBudget',num(s.budgetMs)+' ms / '+num(s.periodMs)+' ms');
  show('appAge',live?num(Math.floor(s.uptimeMs/1000))+' s':'—');
  show('appReplies',num(n.replies));
  show('appFailed',num(n.failures));
  show('appRestarts',num(s.restarts));
  el('appLink').hidden=!n.vhost || !live;
}
function detail(m) {
  const box=el('services');
  box.replaceChildren();
  if (!m.services?.['native-app']) sandbox();
  if (!m.services) {previous=undefined; diagnostics();return;}
  const dt=previous && previous.services.web.restarts===m.services.web.restarts && (m.kernelMs-previous.kernelMs)/1000;
  for(const [id,key] of [['rate','replies'],['okRate','success'],['errorRate','failure']]){
    show(id,dt>0 && m[key]>=previous[key] ? ((m[key]-previous[key])/dt).toFixed(2) : '—');
  }
  diagnostics(m,dt);
  for(const name of ['net','web','signer','lode','starling','counter','starling-blk','native-app']){
    if(!m.services[name]) continue;
    const s=m.services[name];
    const old=previous?.services?.[name];
    const elapsed=old && s.uptimeMs-old.uptimeMs;
    const cpu=dt>0 && elapsed>0 && s.restarts===old.restarts && s.cpuNs>=old.cpuNs ?
      ((s.cpuNs-old.cpuNs)/elapsed/10000).toFixed(2)+'%':'—';
    if(name==='native-app') sandbox(m,cpu);
    const row=box.insertRow();
    for(const text of [s.running===false ? name+' (stopped)' : name,(s.uptimeMs/1000).toFixed(1)+' s',(s.cpuNs/1e9).toFixed(3)+' s',cpu,fromKiB(s.rssKiB),fromKiB(s.peakKiB),num(s.restarts)]){
      row.insertCell().textContent=text;
    }
  }
  previous=m;
  show('high',fromKiB(m.peakKiB));
  const metric=(id,n)=>{if(el(id)) show(id,Number.isSafeInteger(n)?num(n):'\u2014');};
  if(el('scope')) show('scope',m.unmatched?'Refusals since service launch, excluding boot checks':'Refusals since kernel boot');
  metric('logResets',m.logResets);
  metric('serialDrops',m.serialDrops);
  metric('logDropped',m.logDropped);
  metric('httpErrors-client',m.httpErrors?.client);
  metric('httpErrors-s404',m.httpErrors?.s404);
  metric('httpErrors-server',m.httpErrors?.server);
  metric('httpErrors-s500',m.httpErrors?.s500);
  metric('httpErrors-s503',m.httpErrors?.s503);
  metric('unmatched-tcp',m.unmatched?.tcp);
  metric('unmatched-backlog',m.unmatched?.backlog);
  metric('unmatched-charge',m.unmatched?.charge);
  metric('unmatched-udp',m.unmatched?.udp);
  metric('unmatched-icmp',m.unmatched?.icmp);
  metric('unmatched-protocol',m.unmatched?.protocol);
  metric('drops-malformed',m.drops?.malformed);
  metric('drops-notOurs',m.drops?.notOurs);
  show('framesLost',num(m.programFrameRefusals));
  show('charges',num(Object.values(m.quotaRefusals).reduce((a,b)=>a+b,0)));
  show('stackDrop',num(m.drops.noSocket+m.drops.notOurs+m.drops.malformed));
  show('wireDrop',num(m.drops.driverQueue+m.drops.txQueue));
}
function render(m, ms, verified) {
  if (!['uptime','sampled','managedKiB','freeKiB','cpuBp','switches','rx','tx','rxFrames','txFrames','open','refused','replies','quicRx','quicTx','h3Replies'].every(k => Number.isSafeInteger(m[k]) && m[k]>=0)
    || m.cpuBp>10000 || m.freeKiB>m.managedKiB || Math.abs(m.uptime-m.sampled)>4 || m.uptime===last) throw Error();
  if (m.uptime < last) samples.length=0;
  detail(m);
  last=m.uptime;
  const t = m.uptime;
  show('up', t>=86400 ? Math.floor(t/86400)+'d '+Math.floor(t/3600)%24+'h' :
    [Math.floor(t/3600), Math.floor(t/60)%60, t%60].map(n=>String(n).padStart(2,'0')).join(':'));
  show('lat', Math.round(ms)+' ms');
  show('cpu', (m.cpuBp/100).toFixed(2)+'%');
  show('mem', fromKiB(m.managedKiB-m.freeKiB));
  show('managed', 'of '+fromKiB(m.managedKiB)+' managed');
  show('free',fromKiB(m.freeKiB));
  show('rx',bytes(m.rx));
  show('tx',bytes(m.tx));
  show('quic',num(m.quicRx)+' / '+num(m.quicTx));
  show('h3',num(m.h3Replies));
  show('frames',num(m.rxFrames)+' / '+num(m.txFrames));
  for (const key of ['open','replies','switches','refused']) show(key,num(m[key]));
  plot(ms);
  el('state').className='live';
  show('state','Live');
  const proto = performance.getEntriesByName(new URL('/metrics.json',location.href).href).at(-1)?.nextHopProtocol;
  const wire = proto==='h3' ? 'HTTP/3' : proto==='h2' ? 'HTTP/2' : proto==='http/1.1' ? 'HTTP/1.1' : 'HTTPS';
  show('detail',(verified ? 'Verified by gateway' : (location.protocol==='https:' ? 'Ferrix · '+wire : 'Direct HTTP · unverified'))+' · '+new Date().toLocaleTimeString()+' · 5 s interval');
}
function clear(status,message) {
  for (const node of document.querySelectorAll('strong, dd')) node.textContent='—';
  diagnostics();
  sandbox();
  samples.length=0; last=undefined;previous=undefined;el('services').replaceChildren();
  for (const id of ['line','area']) el(id).removeAttribute('d');
  el('point').setAttribute('visibility','hidden');
  el('state').className='';
  show('managed','Managed memory'); show('peak','—'); show('period','No live samples');
  show('state',status); show('detail',message);
}
async function refresh(){
  clearTimeout(timer);
  if (paused || document.hidden || pending) return;
  const start=performance.now();
  const controller=pending=new AbortController();
  const cancel=setTimeout(()=>controller.abort(),3500);
  try{
    const r=await fetch('/metrics.json',{cache:'no-store',credentials:'omit',signal:controller.signal});
    if(!r.ok) throw Error();
    const m=await r.json();
    if(!paused && !document.hidden) render(m,performance.now()-start,location.protocol==='https:' && r.headers.get('X-Ferrix-Source')==='verified');
  }catch{
    if(!paused && !document.hidden) clear('Unavailable','No fresh Ferrix telemetry. Retrying in five seconds.');
  }finally{
    pending=null; clearTimeout(cancel);
    if(!paused && !document.hidden) timer=setTimeout(refresh,5000);
  }
}
function resume(){
  if(paused || document.hidden){ pending?.abort();clearTimeout(timer);clear('Paused','Sampling paused'); }
  else refresh();
}
el('toggle').onclick=()=>{paused=!paused;show('toggle',paused?'Resume':'Pause');resume();};
document.addEventListener('visibilitychange',resume);
refresh();
