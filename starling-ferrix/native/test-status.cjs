const assert=require('node:assert/strict');
const js=require('node:fs').readFileSync(__dirname+'/status.js','utf8');
const {bytes,fromKiB}=require('node:vm').runInNewContext(js.split('const samples =')[0]+';({bytes,fromKiB})');
for (const [v,label] of [[0,'0 B'],[1023,'1,023 B'],[1024,'1 KiB'],[1048576,'1 MiB'],[2**30,'1 GiB'],[2**40,'1 TiB']]) assert.equal(bytes(v),label);
for (const [v,label] of [[69716,'68.1 MiB'],[2436,'2.4 MiB'],[760,'760 KiB'],[28,'28 KiB']]) assert.equal(fromKiB(v),label);
assert(js.includes('fromKiB(s.rssKiB),fromKiB(s.peakKiB)'));
console.log('PASS adaptive units for current and peak RSS');
