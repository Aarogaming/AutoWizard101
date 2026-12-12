// Offline fixture. All positions are in the canvas's logical coordinate space.
"use strict";
class PracticeSession {
  constructor(seed, rounds = 30, maxLevel = 9) {
    this.seed = seed >>> 0;
    this.state = this.seed;
    this.rounds = rounds;
    this.level = 0;
    this.maxLevel = maxLevel;
    this.results = [];
    this.active = null;
  }
  random() {
    this.state = (Math.imul(this.state, 1664525) + 1013904223) >>> 0;
    return this.state / 4294967296;
  }
  next(now) {
    if (this.active || this.results.length >= this.rounds) return this.active;
    const radius = 28;
    this.active = {
      x: radius + Math.floor(this.random() * (800 - 2 * radius)),
      y: radius + Math.floor(this.random() * (420 - 2 * radius)),
      radius, shape: ["disk", "button", "diamond"][Math.floor(this.random() * 3)],
      level: this.level, shown: now, budget: Math.round(1800 * 0.83 ** this.level)
    };
    return this.active;
  }
  observe(now, point = null) {
    const t = this.active;
    if (!t) return;
    const elapsed = Math.max(0, now - t.shown);
    if (!point && elapsed < t.budget) return;
    const error = point ? Math.hypot(point.x - t.x, point.y - t.y) : null;
    const result = elapsed >= t.budget ? "expired" : error <= t.radius / 3 ? "center" : "miss";
    this.results.push({ ...t, elapsed, point, error, result });
    this.active = null;
    if (this.results.length % 5 === 0) {
      const hits = this.results.slice(-5).filter(r => r.result === "center").length;
      if (hits >= 4) this.level = Math.min(this.maxLevel, this.level + 1);
      if (hits <= 2) this.level = Math.max(0, this.level - 1);
    }
  }
}
if (typeof module !== "undefined") module.exports = PracticeSession;
