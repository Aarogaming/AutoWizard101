//! Build-gated connector evidence qualification. Saved facts only; no live arrival claim.

use crate::geometry::EvidenceGrade;

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorEvidence {
    pub id: String,
    pub build_sha256: String,
    pub grade: EvidenceGrade,
    pub settled_pose: bool,
    pub corridor_clear: bool,
    pub confidence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectorQualification {
    pub qualified: bool,
    pub reason: &'static str,
}

/// Qualifies saved connector evidence against the expected client build.
pub fn qualify(
    evidence: &ConnectorEvidence,
    expected_build: &str,
) -> Result<ConnectorQualification, &'static str> {
    if evidence.id.trim().is_empty() || expected_build.trim().is_empty() {
        return Err("connector identity and build are required");
    }
    if evidence.build_sha256 != expected_build {
        return Ok(ConnectorQualification {
            qualified: false,
            reason: "build-mismatch",
        });
    }
    if evidence.grade == EvidenceGrade::Unknown {
        return Ok(ConnectorQualification {
            qualified: false,
            reason: "unknown-evidence",
        });
    }
    if !evidence.confidence.is_finite() || !(0.0..=1.0).contains(&evidence.confidence) {
        return Err("connector confidence must be finite and in [0,1]");
    }
    if !evidence.settled_pose || !evidence.corridor_clear {
        return Ok(ConnectorQualification {
            qualified: false,
            reason: "unsettled-or-obstructed",
        });
    }
    Ok(ConnectorQualification {
        qualified: true,
        reason: "qualified-saved-evidence",
    })
}
