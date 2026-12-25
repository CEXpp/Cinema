import assert from 'node:assert/strict';
import {TARGET, limits, refillAt, ahead, PlaybackMeter, megabytesPerSecond} from '../web/src/preload.ts';

assert.equal(TARGET, 300);
assert.equal(megabytesPerSecond(11), 1.375);
assert.equal(megabytesPerSecond(8, 2), 2);
assert.equal(megabytesPerSecond(6.4, 1.25), 1);
assert.equal(megabytesPerSecond(0), 0);
const mb = 1024 * 1024;
const policy = (ua, ram = 8, touch = 0, save = false) => limits(ua, ram, touch, save, 8);
assert.equal(policy('desktop').bytes,576*mb);
assert.equal(policy('desktop',2).bytes,32*mb);
assert.equal(policy('Android',8,5).bytes,64*mb);
assert.equal(policy('Macintosh',undefined,5).bytes,64*mb);
for (const ua of ['SMART-TV','Android TV','Tizen','webOS','Android AFTMM']) {
  assert.equal(policy(ua).bytes,32*mb);
}
assert.equal(policy('Android',8,5,true).target,24);
assert.ok(refillAt(.8) > refillAt(1.5) && refillAt(1.5)>refillAt(3));
const ranges = {length:2, start:i=>[0,40][i],end:i=>[8,60][i]};
assert.equal(ahead(ranges, 6),2);
assert.equal(ahead(ranges, 14),0);
assert.equal(ahead(ranges, 41),19);
const m=new PlaybackMeter(6);
const now=performance.now();
m.receive(5e6,now+5000);
assert.equal(m.speed(now+5000),8);
assert.equal(m.speed(now+10500),0);
assert.ok(m.ratio(2)<1 && m.ratio(1)>1);
assert.ok(m.waiting(now+7000));
assert.equal(m.seconds({buffered:ranges,currentTime:2}),6);

// Never include disjoint future data in the current playable duration.
m.queue={covers:at=>at>=40, end:120};
assert.equal(m.seconds({buffered:ranges,currentTime:2}),6);
assert.equal(m.seconds({buffered:ranges,currentTime:45}),75);
console.log('Adaptive preload device limits, rate, gaps and buffering passed');
