//! One typed arrival gate; observation-backed facts only, never an inference of success.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrivalKind {
    Coordinate,
    Prompt,
    Zone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrivalContract {
    pub kind: ArrivalKind,
    pub target_id: String,
    pub zone: String,
    pub epoch: String,
    pub required_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrivalObservation {
    pub kind: ArrivalKind,
    pub target_id: String,
    pub zone: String,
    pub epoch: String,
    pub prompt: Option<String>,
    pub loading: bool,
    pub input_released: bool,
    pub fresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrivalResult {
    pub arrived: bool,
    pub reason: &'static str,
}

/// Requires two fresh post-release observations in the same epoch for coordinate/zone arrival.
pub fn evaluate(
    contract: &ArrivalContract,
    observations: &[ArrivalObservation],
) -> Result<ArrivalResult, &'static str> {
    if contract.target_id.trim().is_empty()
        || contract.zone.trim().is_empty()
        || contract.epoch.trim().is_empty()
    {
        return Err("arrival contract is incomplete");
    }
    let qualifying = observations
        .iter()
        .filter(|observation| {
            observation.kind == contract.kind
                && observation.target_id == contract.target_id
                && observation.zone == contract.zone
                && observation.epoch == contract.epoch
                && !observation.loading
                && observation.input_released
                && observation.fresh
        })
        .count();
    if qualifying < 2 {
        return Ok(ArrivalResult {
            arrived: false,
            reason: "insufficient-fresh-observations",
        });
    }
    if contract.kind == ArrivalKind::Prompt {
        let Some(expected) = contract.required_prompt.as_deref() else {
            return Err("prompt arrival needs an exact prompt");
        };
        if expected.trim().is_empty()
            || !observations
                .iter()
                .filter(|observation| observation.kind == ArrivalKind::Prompt)
                .all(|observation| observation.prompt.as_deref() == Some(expected))
        {
            return Ok(ArrivalResult {
                arrived: false,
                reason: "prompt-mismatch",
            });
        }
    }
    Ok(ArrivalResult {
        arrived: true,
        reason: "two-fresh-observations",
    })
}
