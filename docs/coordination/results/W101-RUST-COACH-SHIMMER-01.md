# Gold card shimmer from a Rust coach recommendation

The native preview consumes the JSON result from `maelstrom-replay --combat-coach`.
It matches schema, observation, wizard, duel, round, caster, and card instance
against the reviewed frame binding. The highlight clears for expired samples,
another turn, a selected card, duplicate IDs, disabled cards, and boxes outside
the normalized client area. The renderer uses an animated-sheen parameter and
paints along the card edge, leaving its artwork readable.

```text
ProjectMaelstrom.exe --preview-w101-combat-shimmer <coach-result.json> <frame-binding.json> <source.png> <new-preview.png>
```

The preview checks the image SHA-256 and dimensions before drawing. It works
with saved data and has no window discovery or game input path. The frame
binding supplies reviewed client-relative rectangles. Raw UI-tree layout
rectangles, including card positions relative to the hand container, still
require a validated transform before they can anchor an in-game overlay.

The offline demonstration uses the existing synthetic coach turn on a manually
marked crop from the Team Up recording. The marked card shows the visual
treatment. Its placement does not imply that the Rust model recommended that
spell for the recorded fight. Connecting this renderer to live hand geometry,
and turning a recommendation into an action, remain separate qualification steps.

The fresh replay changed pixels only around the annotated rectangle. An expired
recommendation produced a pixel-identical image. A frame binding with a missing
selection flag returned an error and produced no image. The four native shimmer
tests and the 4,486-test full native suite passed. See
`.local/w101-team-up-recognition-01/preview-receipts.json` and `native-full.trx`.
