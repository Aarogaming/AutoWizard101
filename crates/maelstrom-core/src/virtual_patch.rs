#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `virtual_patch`: Digest-bound in-memory candidate patch staging and explicit review
//! materialization (`PROP-AUTOFILL-RUST-01`, `PROP-DISTILL-01`).
//!
//! Ensures synthesized or autofilled workspace artifacts (`manifest.json`, `hud-calib.json`,
//! `decks.json`, `.wit` adapters) remain strictly in-memory `Candidate` proposals bound to
//! FIPS 180-4 SHA-256 base-file and hunk digests. No content is materialized unless every
//! hunk's integrity digest, relative workspace path, base-file digest, and explicit human
//! [`ReviewDisposition::Approved`] decision match.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.patch.virtual-stage",
        inputs: &["candidate-hunks", "digests"],
        outputs: &["patch-set", "integrity-verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// FIPS 180-4 SHA-256 initial hash state words (`H0..H7`).
const SHA256_INIT: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// FIPS 180-4 SHA-256 round constants (`K0..K63`: first 32 bits of fractional cube roots of first 64 primes).
const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

#[inline]
fn compress_sha256_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        let off = i * 4;
        w[i] = u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];

    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// hot_path
///
/// Computes the FIPS 180-4 256-bit SHA-256 digest of `data` without heap allocation.
#[must_use]
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut state = SHA256_INIT;
    let mut chunks = data.chunks_exact(64);
    for chunk in &mut chunks {
        let mut block = [0u8; 64];
        block.copy_from_slice(chunk);
        compress_sha256_block(&mut state, &block);
    }

    let rem = chunks.remainder();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut tail = [0u8; 64];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;

    if rem.len() >= 56 {
        compress_sha256_block(&mut state, &tail);
        tail = [0u8; 64];
    }
    tail[56..64].copy_from_slice(&bit_len.to_be_bytes());
    compress_sha256_block(&mut state, &tail);

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        let bytes = word.to_be_bytes();
        let off = i * 4;
        out[off..off + 4].copy_from_slice(&bytes);
    }
    out
}

/// Computes the lowercase 64-character hexadecimal FIPS 180-4 SHA-256 digest of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = sha256_bytes(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Validates that `path` is a clean relative workspace path (`games/minecraft/manifest.json`)
/// with no traversal (`..`), drive prefixes (`C:`), leading slashes, or NUL bytes.
pub fn validate_relative_workspace_path(path: &str) -> Result<(), VirtualPatchError> {
    let trimmed = path.trim();
    if trimmed.is_empty()
        || trimmed != path
        || path.contains('\0')
        || path.contains('\\')
        || path.starts_with('/')
        || path.contains(':')
    {
        return Err(VirtualPatchError::UnsafeWorkspacePath(path.to_string()));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(VirtualPatchError::UnsafeWorkspacePath(path.to_string()));
        }
    }
    Ok(())
}

/// Fail-closed validation and materialization errors for [`CandidatePatchSet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualPatchError {
    /// Target path is absolute, contains backslashes/drive letters, or traverses `..`.
    UnsafeWorkspacePath(String),
    /// Patch indices are not strictly contiguous (`0..n`).
    NonContiguousPatchIndex {
        /// Expected index in sequence.
        expected: usize,
        /// Observed hunk index.
        actual: usize,
    },
    /// Existing-file edit supplied an empty `search_block`, or new-file hunk supplied a non-empty `search_block`.
    InvalidHunkAnchor {
        /// Index of invalid hunk.
        patch_index: usize,
        /// Reason for failure.
        reason: String,
    },
    /// Recomputed hunk or patch-set SHA-256 digest did not match the stored digest.
    DigestMismatch {
        /// Subject (`hunk[i]` or `patch_set`).
        subject: String,
        /// Expected hex digest.
        expected: String,
        /// Observed/recomputed hex digest.
        actual: String,
    },
    /// Target file's current digest on disk/memory diverged from `base_digest`.
    StaleBaseDigest {
        /// Relative workspace path.
        file_path: String,
        /// Expected base digest (`None` means file must not exist yet).
        expected: Option<String>,
        /// Observed base digest (`None` means file does not exist).
        actual: Option<String>,
    },
    /// Approved hunk's `search_block` was absent from the current content.
    SearchBlockNotFound {
        /// Index of failed hunk.
        patch_index: usize,
        /// Relative workspace path.
        file_path: String,
    },
    /// Approved hunk's `search_block` matched more than once in the current content.
    AmbiguousSearchBlock {
        /// Index of ambiguous hunk.
        patch_index: usize,
        /// Relative workspace path.
        file_path: String,
        /// Number of occurrences found.
        occurrences: usize,
    },
}

/// Provenance header binding a [`CandidatePatchSet`] to its generator and input trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchProvenance {
    /// Identifier of the autofill/foundry generator (`skeleton_autofill_v1`).
    pub generator_id: String,
    /// SHA-256 digest of the source demonstration trace or replay bundle.
    pub source_trace_digest: String,
    /// Target workspace slug (`minecraft`, `w101`).
    pub target_workspace_slug: String,
}

/// Input specification used to construct one [`CandidatePatchHunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateHunkSpec {
    /// Relative forward-slash workspace path (`games/minecraft/manifest.json`).
    pub file_path: String,
    /// Expected SHA-256 hex digest of the existing file, or `None` when creating a new file.
    pub base_digest: Option<String>,
    /// Exact single-match anchor block to replace (`""` only when `base_digest` is `None`).
    pub search_block: String,
    /// Replacement block (or full new file content when `base_digest` is `None`).
    pub replace_block: String,
    /// Human-inspectable GlassBox explanation for why this candidate hunk was proposed.
    pub rationale: String,
}

/// Single digest-bound in-memory candidate edit hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidatePatchHunk {
    /// Zero-based sequential index inside the parent [`CandidatePatchSet`].
    pub patch_index: usize,
    /// Validated relative workspace path.
    pub file_path: String,
    /// Expected SHA-256 hex digest of the file prior to applying this file's hunks (`None` = new file).
    pub base_digest: Option<String>,
    /// Exact anchor substring to replace.
    pub search_block: String,
    /// Proposed replacement substring.
    pub replace_block: String,
    /// GlassBox rationale surfaced in Studio review UI.
    pub rationale: String,
    /// Canonical SHA-256 hex digest over `(patch_index, file_path, base_digest, search_block, replace_block)`.
    pub hunk_digest: String,
}

impl CandidatePatchHunk {
    /// Computes the canonical length-prefixed SHA-256 digest for this hunk's content fields.
    #[must_use]
    pub fn compute_digest(
        patch_index: usize,
        file_path: &str,
        base_digest: Option<&str>,
        search_block: &str,
        replace_block: &str,
    ) -> String {
        let base_str = base_digest.unwrap_or("<NEW>");
        let canonical = format!(
            "hunk:v1|idx={patch_index}|path={}:{file_path}|base={}:{base_str}|search={}:{search_block}|replace={}:{replace_block}",
            file_path.len(),
            base_str.len(),
            search_block.len(),
            replace_block.len(),
        );
        sha256_hex(canonical.as_bytes())
    }
}

/// Digest-bound collection of candidate hunks staged in memory prior to human review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidatePatchSet {
    /// Generator and trace provenance metadata.
    pub provenance: PatchProvenance,
    /// Ordered candidate hunks (`0..hunks.len()`).
    pub hunks: Vec<CandidatePatchHunk>,
    /// Canonical SHA-256 hex digest binding provenance and all `hunk_digest` values.
    pub patch_set_digest: String,
}

/// Alias matching Foundation/Studio `VirtualPatchSet` terminology.
pub type VirtualPatchSet = CandidatePatchSet;

impl CandidatePatchSet {
    /// Validates all hunk specs and constructs a digest-sealed [`CandidatePatchSet`].
    pub fn build(
        provenance: PatchProvenance,
        specs: Vec<CandidateHunkSpec>,
    ) -> Result<Self, VirtualPatchError> {
        let mut hunks = Vec::with_capacity(specs.len());
        for (idx, spec) in specs.into_iter().enumerate() {
            validate_relative_workspace_path(&spec.file_path)?;
            if spec.base_digest.is_some() && spec.search_block.is_empty() {
                return Err(VirtualPatchError::InvalidHunkAnchor {
                    patch_index: idx,
                    reason: "existing-file hunk requires non-empty search_block".to_string(),
                });
            }
            if spec.base_digest.is_none() && !spec.search_block.is_empty() {
                return Err(VirtualPatchError::InvalidHunkAnchor {
                    patch_index: idx,
                    reason: "new-file hunk (base_digest=None) requires empty search_block"
                        .to_string(),
                });
            }
            let hunk_digest = CandidatePatchHunk::compute_digest(
                idx,
                &spec.file_path,
                spec.base_digest.as_deref(),
                &spec.search_block,
                &spec.replace_block,
            );
            hunks.push(CandidatePatchHunk {
                patch_index: idx,
                file_path: spec.file_path,
                base_digest: spec.base_digest,
                search_block: spec.search_block,
                replace_block: spec.replace_block,
                rationale: spec.rationale,
                hunk_digest,
            });
        }

        let patch_set_digest = Self::compute_set_digest(&provenance, &hunks);
        Ok(Self {
            provenance,
            hunks,
            patch_set_digest,
        })
    }

    /// Computes the top-level SHA-256 digest over provenance and ordered hunk digests.
    #[must_use]
    pub fn compute_set_digest(
        provenance: &PatchProvenance,
        hunks: &[CandidatePatchHunk],
    ) -> String {
        let mut buf = format!(
            "patchset:v1|gen={}:{}|trace={}:{}|slug={}:{}|count={}",
            provenance.generator_id.len(),
            provenance.generator_id,
            provenance.source_trace_digest.len(),
            provenance.source_trace_digest,
            provenance.target_workspace_slug.len(),
            provenance.target_workspace_slug,
            hunks.len(),
        );
        for h in hunks {
            buf.push('|');
            buf.push_str(&h.hunk_digest);
        }
        sha256_hex(buf.as_bytes())
    }

    /// Re-verifies every relative path, contiguous index, hunk digest, and top-level patch-set digest.
    pub fn verify_integrity(&self) -> Result<(), VirtualPatchError> {
        for (expected_idx, hunk) in self.hunks.iter().enumerate() {
            if hunk.patch_index != expected_idx {
                return Err(VirtualPatchError::NonContiguousPatchIndex {
                    expected: expected_idx,
                    actual: hunk.patch_index,
                });
            }
            validate_relative_workspace_path(&hunk.file_path)?;
            if hunk.base_digest.is_some() && hunk.search_block.is_empty() {
                return Err(VirtualPatchError::InvalidHunkAnchor {
                    patch_index: expected_idx,
                    reason: "existing-file hunk requires non-empty search_block".to_string(),
                });
            }
            if hunk.base_digest.is_none() && !hunk.search_block.is_empty() {
                return Err(VirtualPatchError::InvalidHunkAnchor {
                    patch_index: expected_idx,
                    reason: "new-file hunk (base_digest=None) requires empty search_block"
                        .to_string(),
                });
            }
            let actual_hunk = CandidatePatchHunk::compute_digest(
                hunk.patch_index,
                &hunk.file_path,
                hunk.base_digest.as_deref(),
                &hunk.search_block,
                &hunk.replace_block,
            );
            if actual_hunk != hunk.hunk_digest {
                return Err(VirtualPatchError::DigestMismatch {
                    subject: format!("hunk[{expected_idx}]"),
                    expected: hunk.hunk_digest.clone(),
                    actual: actual_hunk,
                });
            }
        }

        let actual_set = Self::compute_set_digest(&self.provenance, &self.hunks);
        if actual_set != self.patch_set_digest {
            return Err(VirtualPatchError::DigestMismatch {
                subject: "patch_set".to_string(),
                expected: self.patch_set_digest.clone(),
                actual: actual_set,
            });
        }
        Ok(())
    }
}

/// Explicit per-hunk human review disposition (`Approved` is required before materialization).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewDisposition {
    /// Reviewer explicitly approved materializing this hunk.
    Approved,
    /// Reviewer rejected this hunk.
    Rejected,
    /// Reviewer requested follow-up adjustments; treated as non-materializable.
    NeedsChanges,
}

/// Digest-pinned reviewer decision for a single hunk index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewDecision {
    /// Target `patch_index` inside [`CandidatePatchSet`].
    pub patch_index: usize,
    /// Reviewer verdict.
    pub disposition: ReviewDisposition,
    /// SHA-256 `hunk_digest` the reviewer inspected when recording this decision.
    pub expected_hunk_digest: String,
    /// Optional audit note.
    pub reviewer_note: Option<String>,
}

/// Explicit human review selection gating which hunks of a [`CandidatePatchSet`] may materialize.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewSelection {
    decisions: BTreeMap<usize, ReviewDecision>,
}

impl ReviewSelection {
    /// Creates an empty review selection (all hunks unapproved by default).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a digest-pinned [`ReviewDecision`] for `decision.patch_index`.
    pub fn record(&mut self, decision: ReviewDecision) {
        self.decisions.insert(decision.patch_index, decision);
    }

    /// Materializes the updated content for `file_path` in memory by applying ONLY explicitly
    /// [`ReviewDisposition::Approved`] hunks after verifying patch-set integrity and `base_digest`.
    ///
    /// Returns `Ok(None)` when zero hunks targeting `file_path` are `Approved`.
    pub fn apply_approved_to_content(
        &self,
        patch_set: &CandidatePatchSet,
        file_path: &str,
        current_content: Option<&str>,
    ) -> Result<Option<String>, VirtualPatchError> {
        patch_set.verify_integrity()?;
        validate_relative_workspace_path(file_path)?;

        let mut approved_hunks = Vec::new();
        for hunk in patch_set.hunks.iter().filter(|h| h.file_path == file_path) {
            if let Some(decision) = self.decisions.get(&hunk.patch_index) {
                if decision.disposition == ReviewDisposition::Approved {
                    if decision.expected_hunk_digest != hunk.hunk_digest {
                        return Err(VirtualPatchError::DigestMismatch {
                            subject: format!("review_decision[{}]", hunk.patch_index),
                            expected: decision.expected_hunk_digest.clone(),
                            actual: hunk.hunk_digest.clone(),
                        });
                    }
                    approved_hunks.push(hunk);
                }
            }
        }

        if approved_hunks.is_empty() {
            return Ok(None);
        }

        let actual_base = current_content.map(|c| sha256_hex(c.as_bytes()));
        let expected_base = &approved_hunks[0].base_digest;
        if &actual_base != expected_base {
            return Err(VirtualPatchError::StaleBaseDigest {
                file_path: file_path.to_string(),
                expected: expected_base.clone(),
                actual: actual_base,
            });
        }

        let mut working = current_content.unwrap_or("").to_string();
        for (step, hunk) in approved_hunks.iter().enumerate() {
            if step > 0 && &hunk.base_digest != expected_base {
                return Err(VirtualPatchError::StaleBaseDigest {
                    file_path: file_path.to_string(),
                    expected: hunk.base_digest.clone(),
                    actual: expected_base.clone(),
                });
            }

            if hunk.base_digest.is_none() {
                working = hunk.replace_block.clone();
            } else {
                let occurrences = working.matches(&hunk.search_block).count();
                if occurrences == 0 {
                    return Err(VirtualPatchError::SearchBlockNotFound {
                        patch_index: hunk.patch_index,
                        file_path: file_path.to_string(),
                    });
                }
                if occurrences > 1 {
                    return Err(VirtualPatchError::AmbiguousSearchBlock {
                        patch_index: hunk.patch_index,
                        file_path: file_path.to_string(),
                        occurrences,
                    });
                }
                working = working.replacen(&hunk.search_block, &hunk.replace_block, 1);
            }
        }

        Ok(Some(working))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_fips_180_4_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn selective_review_materializes_only_approved_hunks_and_preserves_unapproved() {
        let initial_manifest =
            "{\n  \"slot_jump\": \"Unbound\",\n  \"slot_sprint\": \"Unbound\"\n}\n";
        let base_digest = sha256_hex(initial_manifest.as_bytes());
        let provenance = PatchProvenance {
            generator_id: "skeleton_autofill_v1".to_string(),
            source_trace_digest: sha256_hex(b"demo_trace_01"),
            target_workspace_slug: "minecraft".to_string(),
        };

        let patch_set = CandidatePatchSet::build(
            provenance,
            alloc::vec![
                CandidateHunkSpec {
                    file_path: "games/minecraft/manifest.json".to_string(),
                    base_digest: Some(base_digest.clone()),
                    search_block: "\"slot_jump\": \"Unbound\"".to_string(),
                    replace_block: "\"slot_jump\": \"Candidate\"".to_string(),
                    rationale: "Observed Spacebar jump transition in demo_trace_01".to_string(),
                },
                CandidateHunkSpec {
                    file_path: "games/minecraft/manifest.json".to_string(),
                    base_digest: Some(base_digest),
                    search_block: "\"slot_sprint\": \"Unbound\"".to_string(),
                    replace_block: "\"slot_sprint\": \"Candidate\"".to_string(),
                    rationale: "Ambiguous sprint modifier; hold for review".to_string(),
                },
            ],
        )
        .unwrap();

        let mut selection = ReviewSelection::new();
        selection.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: Some("Confirmed Spacebar jump".to_string()),
        });
        selection.record(ReviewDecision {
            patch_index: 1,
            disposition: ReviewDisposition::Rejected,
            expected_hunk_digest: patch_set.hunks[1].hunk_digest.clone(),
            reviewer_note: Some("Keep Unbound until LCtrl vs LShift check".to_string()),
        });

        let updated = selection
            .apply_approved_to_content(
                &patch_set,
                "games/minecraft/manifest.json",
                Some(initial_manifest),
            )
            .unwrap()
            .unwrap();
        assert!(updated.contains("\"slot_jump\": \"Candidate\""));
        assert!(updated.contains("\"slot_sprint\": \"Unbound\""));
    }

    #[test]
    fn rejects_traversal_paths_stale_base_digest_and_tampered_hunks() {
        assert!(matches!(
            validate_relative_workspace_path("../Cargo.toml"),
            Err(VirtualPatchError::UnsafeWorkspacePath(_))
        ));
        assert!(matches!(
            validate_relative_workspace_path("C:\\Windows\\win.ini"),
            Err(VirtualPatchError::UnsafeWorkspacePath(_))
        ));
        assert!(matches!(
            validate_relative_workspace_path("/etc/passwd"),
            Err(VirtualPatchError::UnsafeWorkspacePath(_))
        ));

        let original = "key = 1\n";
        let mut patch_set = CandidatePatchSet::build(
            PatchProvenance {
                generator_id: "autofill".to_string(),
                source_trace_digest: sha256_hex(b"t"),
                target_workspace_slug: "w101".to_string(),
            },
            alloc::vec![CandidateHunkSpec {
                file_path: "games/w101/calib.toml".to_string(),
                base_digest: Some(sha256_hex(original.as_bytes())),
                search_block: "key = 1".to_string(),
                replace_block: "key = 2".to_string(),
                rationale: "Update calib".to_string(),
            }],
        )
        .unwrap();

        let mut selection = ReviewSelection::new();
        selection.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: None,
        });

        // Stale base file must fail closed before applying anything.
        let stale_err = selection
            .apply_approved_to_content(&patch_set, "games/w101/calib.toml", Some("key = 999\n"))
            .unwrap_err();
        assert!(matches!(
            stale_err,
            VirtualPatchError::StaleBaseDigest { .. }
        ));

        // Post-build mutation of replace_block without recomputing digests fails integrity check.
        patch_set.hunks[0].replace_block = "key = 9999".to_string();
        let tamper_err = selection
            .apply_approved_to_content(&patch_set, "games/w101/calib.toml", Some(original))
            .unwrap_err();
        assert!(matches!(
            tamper_err,
            VirtualPatchError::DigestMismatch { .. }
        ));
    }
}
