# Live wizard-identity extraction — attempt 1 (2026-11-25)

Goal: extract the wizard ID **without** UI/Capture, using only reviewed client-side reads.

## Method

`tools/probe_wizard_identity_live.py` (deimos env: pymem + wizwalker) reads the running
client's module base/size/SHA-256 with minimal process rights, then checks whether
`tools/w101_identity.py` has a reviewed profile for that exact build. If it has one,
`--with-identity` obtains the current stats base through the reviewed wizwalker hook and
calls `read_identity()` — no UI tree, no window capture, no input.

## Result (live, PID 66616)

```json
{ "base": "0x7ff7ef700000", "image_size": "0x37bb000",
  "image_sha256": "00fbb2ad9733cdc24f9ac8a482f47c92124168825b56e77bea760a0d95fe4130",
  "reviewed_profile": false, "characterKey": null, "reason": "owner-profile-unreviewed" }
```

An earlier read in the same session reported `d69eb1bb…` for the same PID — the full-image
digest of live module memory changed between reads. Both digests are outside the reviewed
profiles (`d410a246…`, `818dbe66…`).

## What this means

- The reviewed memory-only identity reader **fails closed** on an unreviewed build: no
  `characterKey` / wizard ID is produced. That is the intended safety behavior.
- The wizard ID cannot be extracted here without first adding a reviewed identity profile
  for the exact running build (instruction signatures + RVAs, as in `w101_identity._PROFILES`).
- The digest instability means build pinning must use a stable artifact — e.g., the on-disk
  executable (`tools/w101_identity.py` pins the image hash of the installed binary), not a
  snapshot of live module memory. Confirm against `GameExperiments.Digest(imagePath)`.

## On-disk digest (stable artifact)

```
C:\ProgramData\KingsIsle Entertainment\Wizard101\Bin\WizardGraphicalClient.exe
sha256 = 12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960
```

This also matches neither `d410a246…` nor `818dbe66…`. The running client is an
**unreviewed build**; extracting the wizard ID requires a new reviewed identity profile
(instruction signatures + RVAs) for this exact image first. That is a separate task and
needs owner/coordinator direction before any hook activation.

## Next

1. Compute the on-disk image digest of `C:\ProgramData\KingsIsle Entertainment\Wizard101\Bin\WizardGraphicalClient.exe`
   and compare to the two reviewed profiles.
2. If it differs, stop: the build needs a reviewed identity profile (separate task).
3. Do not enable hooks or UI/capture reads without an owner-scoped task for that build.

### Profile gap audit (2026-11-25, backend only)

What `tools/w101_identity.py` needs for a new `12fe6958…` profile: exact `SizeOfImage`, the
client/sentinel/buckets/mask RVAs, and seven instruction signatures with expected bytes from
the client's object-registry lookup path. All are enforced before any dependent read.

What exists offline: the decompile docs (`W101_CLIENT_DECOMPILATION_20261121.md`, phase 2/3,
learnings), the `gameclient_review2.py`/`gameclient_callees.py` static-equivalence method, a
`shift_profile.py` method that derives address deltas from paired decompile exports, and 11
identity-related hypotheses in `.local/hypothesis-ledger-12fe6958.json` (all `holds`).

What is **missing**: those 11 hypotheses cover `CharacterBody*`, `GameClient::MSG_Character*`
and character-selection functions — **not** the `client-object-registry` lookup itself. No
offline artifact gives the new build's registry RVAs or instruction bytes. A shift-only guess
would be a hypothesis, not a reviewed profile.

Decision: **do not add a profile**. Memory-only wizard-ID extraction stays blocked until a
reviewer supplies those addresses/bytes and the owner approves the profile. No hook or capture
was used to reach this conclusion.

Claim: `WIZARD-LIVE-IDENTITY-01`.
