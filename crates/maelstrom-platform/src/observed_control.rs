//! One attempt to activate a named menu control and verify the resulting screen.
//! The resident controller supplies trusted observations in client pixels, validates
//! the live lease and takeover latches at dispatch, and owns button release.
//!
//! Registered as `platform.vision.control-resolve`: resolving a label to a click point is pure;
//! the click itself is a caller-supplied closure and never happens inside this module.
use maelstrom_core::data_service::{CallSpec, Capability, CapabilityProvider, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.control-resolve",
        inputs: &["observed-controls", "label"],
        outputs: &["click-point"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Contract of `platform.vision.control-resolve`: where to click a named control, if unambiguous.
pub struct ResolveControl;

/// Observed controls, the client size and the label wanted.
pub struct ControlQuery<'a> {
    /// Visible controls in client pixels: label, left/top/right/bottom.
    pub controls: &'a [(&'a str, [u32; 4])],
    /// Client width and height.
    pub size: [u32; 2],
    /// Label to find, matched ignoring ASCII case.
    pub label: &'a str,
}

impl Capability for ResolveControl {
    const ID: &'static str = "platform.vision.control-resolve";
    type Request<'a> = ControlQuery<'a>;
    type Response = Result<[u32; 2], String>;
}

/// Answers [`ResolveControl`] with [`control_center`].
pub struct ControlResolver;

impl CapabilityProvider<ResolveControl> for ControlResolver {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, q: ControlQuery<'_>) -> Result<[u32; 2], String> {
        control_center(q.controls, q.size, q.label)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// The pinned client surface an observation or click belongs to.
pub struct Surface {
    pub pid: u32,
    pub hwnd: u64,
    pub generation: u64,
    pub size: [u32; 2],
}

/// One fresh, identity-bound observation of the client screen.
pub struct ScreenObservation<'a> {
    pub target: Surface,
    pub sequence: u64,
    pub captured_ms: u64,
    pub pause_menu: Option<bool>,
    pub gameplay_hud: Option<bool>,
    /// Visible controls in pinned client coordinates: label, left/top/right/bottom.
    pub controls: &'a [(&'a str, [u32; 4])],
}

/// A single-use attempt to leave a pause menu; a dispatch error still consumes it.
pub struct ResumeAttempt {
    target: Surface,
    attempted: bool,
    dispatched: Option<(u64, u64)>,
}

impl ResumeAttempt {
    pub fn new(target: Surface) -> Self {
        Self {
            target,
            attempted: false,
            dispatched: None,
        }
    }

    /// A dispatch error consumes the attempt because the click might have landed.
    pub fn activate(
        &mut self,
        frame: &ScreenObservation<'_>,
        now: u64,
        max_age: u64,
        leased_click: impl FnOnce(Surface, [u32; 2]) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.attempted {
            return Err("attempt already dispatched".into());
        }
        if self.target != frame.target
            || self.target.hwnd == 0
            || self.target.pid == 0
            || now
                .checked_sub(frame.captured_ms)
                .is_none_or(|age| age > max_age)
            || frame.pause_menu != Some(true)
        {
            return Err("invalid resume observation".into());
        }
        let point = control_center(frame.controls, frame.target.size, "Resume Game")?;
        self.attempted = true;
        leased_click(self.target, point)?;
        self.dispatched = Some((frame.sequence, now));
        Ok(())
    }

    pub fn resumed(&self, frame: &ScreenObservation<'_>, now: u64, max_age: u64) -> bool {
        self.dispatched.is_some_and(|(seq, at)| {
            frame.target == self.target
                && frame.sequence > seq
                && frame.captured_ms > at
                && now
                    .checked_sub(frame.captured_ms)
                    .is_some_and(|age| age <= max_age)
                && frame.pause_menu == Some(false)
                && frame.gameplay_hud == Some(true)
        })
    }
}

/// Resolve one observed label within the client surface, for menus across game packs.
pub fn control_center(
    controls: &[(&str, [u32; 4])],
    size: [u32; 2],
    label_text: &str,
) -> Result<[u32; 2], String> {
    let mut matches = controls
        .iter()
        .filter(|(label, _)| label.eq_ignore_ascii_case(label_text));
    let Some((_, [x, y, r, b])) = matches.next().copied() else {
        return Err("control missing".into());
    };
    if matches.next().is_some() || x >= r || y >= b || r > size[0] || b > size[1] {
        return Err("ambiguous or out-of-bounds control".into());
    }
    Ok([x + (r - x) / 2, y + (b - y) / 2])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_uses_observed_bounds_and_requires_unique_label() {
        let controls = [
            ("Resume Game", [147, 274, 607, 312]),
            ("Settings", [147, 321, 607, 359]),
        ];
        assert_eq!(
            control_center(&controls, [1280, 676], "Settings").unwrap(),
            [377, 340]
        );
        assert!(control_center(&[controls[1], controls[1]], [1280, 676], "Settings").is_err());
        assert!(control_center(&controls, [320, 200], "Settings").is_err());
    }
    #[test]
    fn one_click_then_fresh_hud() {
        let target = Surface {
            pid: 1,
            hwnd: 2,
            generation: 3,
            size: [800, 600],
        };
        let mut a = ResumeAttempt::new(target);
        let mut f = ScreenObservation {
            target,
            sequence: 9,
            captured_ms: 100,
            pause_menu: Some(true),
            gameplay_hud: None,
            controls: &[("Resume Game", [100, 120, 300, 160])],
        };
        assert!(a.activate(&f, 200, 20, |_, _| panic!()).is_err());
        a.activate(&f, 110, 20, |_, point| {
            assert_eq!(point, [200, 140]);
            Ok(())
        })
        .unwrap();
        assert!(a.activate(&f, 111, 20, |_, _| panic!()).is_err());
        f.pause_menu = Some(false);
        f.gameplay_hud = Some(true);
        assert!(!a.resumed(&f, 112, 20));
        f.sequence += 1;
        f.captured_ms = 112;
        assert!(a.resumed(&f, 113, 20));
        f.gameplay_hud = None;
        assert!(!a.resumed(&f, 113, 20));
    }
}

/// Menu shortcut replay and dispatch share a single-attempt lifecycle. The caller
/// owns focus, lease and takeover checks immediately before sending the key.
impl ResumeAttempt {
    pub fn escape_from_pause(
        &mut self,
        frame: &ScreenObservation<'_>,
        foreground: bool,
        now: u64,
        max_age: u64,
        send_escape: impl FnOnce(Surface) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.attempted
            || !foreground
            || frame.target != self.target
            || frame.sequence == 0
            || now
                .checked_sub(frame.captured_ms)
                .is_none_or(|age| age > max_age)
            || frame.pause_menu != Some(true)
            || frame.gameplay_hud != Some(false)
        {
            return Err("pause, focus, target or freshness unverified".into());
        }
        self.attempted = true;
        send_escape(self.target)?;
        self.dispatched = Some((frame.sequence, now));
        Ok(())
    }
}

/// Read one English Bedrock Position row from full-frame OCR. An ambiguous or
/// incomplete row cannot serve as a movement baseline.
pub fn hud_block_position(text: &str) -> Option<[i32; 3]> {
    let mut rows = text.lines().filter_map(|row| {
        let (label, value) = row.split_once(':')?;
        label
            .trim()
            .eq_ignore_ascii_case("Position")
            .then_some(value)
    });
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let mut values = row.split(',').map(|v| v.trim().parse::<i32>().ok());
    let point = [values.next()??, values.next()??, values.next()??];
    values.next().is_none().then_some(point)
}

/// Displacement between displayed block coordinates, including elevation.
pub fn displayed_block_displacement(before: [i32; 3], after: [i32; 3]) -> f64 {
    let delta = |i: usize| f64::from(after[i]) - f64::from(before[i]);
    delta(0).hypot(delta(1)).hypot(delta(2))
}

#[cfg(test)]
mod movement_evidence_tests {
    use super::*;

    #[test]
    fn displacement_uses_the_hud_and_preserves_negative_coordinates() {
        let before = hud_block_position("HUD\nPosition: -3, 70, -6").unwrap();
        let after = hud_block_position("Position: 0, 70, -2").unwrap();
        assert_eq!(displayed_block_displacement(before, after), 5.0);
    }

    #[test]
    fn ambiguous_incomplete_and_non_hud_rows_have_no_position() {
        for text in [
            "Position: 1,2,3\nPosition: 4,5,6",
            "Position: 1,?,3",
            "Position: 1,2",
            "Position: 1,2,3,4",
            "Spawn position: 1,2,3",
        ] {
            assert_eq!(hud_block_position(text), None);
        }
    }
}
