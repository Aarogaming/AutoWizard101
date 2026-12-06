# Wizard101 module capture latency

Prior Bastion observations at 2544 × 1372 reached recognition with frame ages
of approximately 381 ms and 451 ms. Both exceeded the existing 300 ms visual
freshness limit. One follow-up capture also timed out.

The live module observer now sends the captured bitmap directly to the
existing Windows OCR reader when a bounded bitmap fits the 16 MiB evidence
budget. The same frame is written once as a BMP and identified by the
artifact's SHA-256. The original capture timestamp, capture geometry,
control bounds and scheduler checks still apply. Capture-only reads and
larger windows retain the existing PNG path.

Offline checks verify the source bitmap is supplied to recognition,
the persisted image preserves its pixels and corresponds to the report's
hash and capture timestamp, and the bitmap budget accepts 2544 × 1372
while preserving the PNG path for 3840 × 2160.

The warnings-as-errors build, scoped whitespace and analyzer checks, 56
focused tests, and all 3,880 native tests passed. Receipts are
`.local/module-capture-latency-focused.trx` and
`.local/module-capture-latency-full.trx`.

The read-only Bastion check attached to the original Wizard101 process.
The UI reader saw stable native Idle, no loading, and the interaction
prompt. UI hook restoration was confirmed. Both capture attempts expired
before the observer had a usable frame, so the command exited 2 with
confirmed cleanup and zero inputs. The new bitmap-to-OCR path has no live
timing measurement from this run. Upkeep input was withheld.
Receipt: `.local/w101-module-bitmap-fdde39f8/observe.json`.
