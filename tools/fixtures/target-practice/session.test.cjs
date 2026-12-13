const assert = require("node:assert/strict");
const test = require("node:test");
const Session = require("./session.js");
test("same seed reproduces layout, center hits accelerate and misses slow the next block", () => {
  const a = new Session(91), b = new Session(91);
  for (let i = 0; i < 30; i++) {
    const now = i * 2000, t = a.next(now);
    assert.deepEqual(t,b.next(now));
    const p = i < 5 ? {x:t.x,y:t.y} : {x:0,y:0};
    for (const s of [a,b]) { s.observe(now+10,p); s.observe(now+11,p); }
    assert.equal(a.results.length, i+1);
    if (i===4) assert.equal(a.level,1);
    if (i===9) assert.equal(a.level,0);
  }
  assert.equal(a.next(60000), null);
});
test("a late center click expires; early polling preserves the target", () => {
  const s = new Session(0), t = s.next(100);
  s.observe(101); assert.equal(s.next(102),t);
  s.observe(100+t.budget,{x:t.x,y:t.y});
  assert.equal(s.results[0].result,"expired");
});
