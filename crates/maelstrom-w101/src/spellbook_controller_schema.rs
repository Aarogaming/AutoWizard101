//! `spellbook_controller_schema`: W101 Spellbook menu overlay and card generation template engine.
//!
//! # Architecture & Domain Integration
//! 1. W101 Spellbook Folio Overlay:
//!    - Simulates the authentic Wizard101 Menu/Spellbook folio layout as a secondary controller overlay.
//!    - Left and Right folio pages with configurable card grid geometry (e.g., 2x2 or 3x2 slots).
//!    - Header bar with Maelstrom spiral seal icon, category navigation tabs, and close ('X') button.
//!    - Page navigation controls (< Prev, Next >).
//! 2. W101 Card Generation Template:
//!    - Mimics the W101 spell card layout to the letter:
//!      - Pip cost orb (top-left, 0..=14 or 'X').
//!      - School border & banner tinting (Fire, Ice, Storm, Myth, Life, Death, Balance, Astral, or AutomationSchool).
//!      - Card name ribbon header.
//!      - Center artwork preview frame.
//!      - Accuracy percentage badge (top-right, e.g. "100%", "85%").
//!      - Description text box with formatted rune/action tokens (`[KeyPulse:W]`, `[TurnRight:45]`, `[HealPotion]`).
//!      - Settings gear button in top-right corner to flip the card.
//! 3. Card Back Studio 5000-esque Ladder Logic:
//!    - Interactive ladder logic diagram on the reverse side of each card (`CardFace::Back`).
//!    - Power rail flow (Left Rail -> Contacts -> Coils -> Right Rail).
//!    - Contact instructions: `XIC` (Examine If Closed / NO), `XIO` (Examine If Open / NC), `Compare` (CMP).
//!    - Coil instructions: `OTE` (Output Energize), `OTL` (Output Latch), `OTU` (Output Unlatch), `TON` (Timer On-Delay).
//!    - Deterministic rung continuity evaluation against world/game state tags.
//! 4. Interaction & Hit-Testing:
//!    - Normalized point hit-testing mapping click coordinates to cards, gear buttons, tabs, or page buttons.
//!    - Bidirectional conversion between `maelstrom_core::MacroCard` / `Deck` and `SpellbookCard` / `SpellbookFolio`.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use maelstrom_core::viewport_grid::{NormalizedPoint, NormalizedRect};
use maelstrom_core::{AutomationSchool, CardPayload, MacroCard};

/// School classification determining theme color, border glyphs, and syntax accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardSchool {
    Fire,
    Ice,
    Storm,
    Myth,
    Life,
    Death,
    Balance,
    Sun,
    Star,
    Moon,
    Shadow,
    Automation(AutomationSchool),
}

impl CardSchool {
    /// Canonical hex color code for UI accents and border renders.
    pub fn color_hex(&self) -> &'static str {
        match self {
            Self::Fire => "#D63312",
            Self::Ice => "#52B2CF",
            Self::Storm => "#8F3FE0",
            Self::Myth => "#1C5AA6",
            Self::Life => "#2E8B38",
            Self::Death => "#242526",
            Self::Balance => "#A87032",
            Self::Sun => "#F4C430",
            Self::Star => "#E0D7FF",
            Self::Moon => "#7992A6",
            Self::Shadow => "#4B2859",
            Self::Automation(AutomationSchool::Combat) => "#BF360C",
            Self::Automation(AutomationSchool::Navigation) => "#B27D26",
            Self::Automation(AutomationSchool::Economy) => "#4A148C",
            Self::Automation(AutomationSchool::Maintenance) => "#1B5E20",
            Self::Automation(AutomationSchool::MetaLogic) => "#0D47A1",
        }
    }

    /// User-facing display title for the school.
    pub fn title(&self) -> &'static str {
        match self {
            Self::Fire => "Fire",
            Self::Ice => "Ice",
            Self::Storm => "Storm",
            Self::Myth => "Myth",
            Self::Life => "Life",
            Self::Death => "Death",
            Self::Balance => "Balance",
            Self::Sun => "Sun",
            Self::Star => "Star",
            Self::Moon => "Moon",
            Self::Shadow => "Shadow",
            Self::Automation(AutomationSchool::Combat) => "Combat Automation",
            Self::Automation(AutomationSchool::Navigation) => "Navigation Automation",
            Self::Automation(AutomationSchool::Economy) => "Economy Automation",
            Self::Automation(AutomationSchool::Maintenance) => "Maintenance Automation",
            Self::Automation(AutomationSchool::MetaLogic) => "MetaLogic Automation",
        }
    }

    /// Maps an `AutomationSchool` into its canonical `CardSchool` representation.
    pub fn from_automation_school(school: AutomationSchool) -> Self {
        Self::Automation(school)
    }
}

/// State determining which side of the card is visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardFace {
    /// Front side: W101 spell card presentation (Artwork, pip cost, accuracy, runes).
    Front,
    /// Back side: Studio 5000-style ladder logic rungs and tag status.
    Back,
}

/// High-level symbolic token displayed in the card description text box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CardRuneToken {
    /// Physical or virtual key press / pulse.
    KeyPulse { key: String, duration_ms: u64 },
    /// Turn heading adjustment in degrees.
    TurnHeading { degrees: f64 },
    /// Movement towards a named waypoint.
    NavigateWaypoint { waypoint_id: String },
    /// Recovery of health or mana.
    RecoverVitals { potion: bool },
    /// In-combat spell card play.
    CastCombatCard { card_name: String, pip_cost: u32 },
    /// Invocation of a child sub-deck.
    SubDeckCall { deck_id: String },
    /// Arbitrary descriptive rune or tooltip text.
    RawText(String),
}

impl CardRuneToken {
    /// Renders the token into standard W101-style bracketed rune notation.
    pub fn to_markup(&self) -> String {
        match self {
            Self::KeyPulse { key, duration_ms } => format!("[KeyPulse: {key} ({duration_ms}ms)]"),
            Self::TurnHeading { degrees } => format!("[Turn: {degrees:+.1}°]"),
            Self::NavigateWaypoint { waypoint_id } => format!("[Goto: {waypoint_id}]"),
            Self::RecoverVitals { potion } => {
                if *potion {
                    "[Potion Refill]".into()
                } else {
                    "[Fountain Heal]".into()
                }
            }
            Self::CastCombatCard {
                card_name,
                pip_cost,
            } => {
                format!("[Cast: {card_name} ({pip_cost}p)]")
            }
            Self::SubDeckCall { deck_id } => format!("[SubDeck: {deck_id}]"),
            Self::RawText(text) => text.clone(),
        }
    }
}

/// Numerical comparison operator for ladder logic contacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompareOp {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

impl CompareOp {
    pub fn evaluate(&self, a: f64, b: f64) -> bool {
        match self {
            Self::Equal => (a - b).abs() < f64::EPSILON,
            Self::NotEqual => (a - b).abs() >= f64::EPSILON,
            Self::Greater => a > b,
            Self::GreaterEqual => a >= b,
            Self::Less => a < b,
            Self::LessEqual => a <= b,
        }
    }
}

/// Input contact instruction for Studio 5000 ladder logic rungs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LadderContact {
    /// Examine If Closed `-[ ]-` (Normally Open): passes continuity if tag evaluates to > 0.5.
    Xic { tag: String },
    /// Examine If Open `-[/] -` (Normally Closed): passes continuity if tag evaluates to <= 0.5.
    Xio { tag: String },
    /// Comparison Contact `-[CMP A op B]-`: compares a named tag against a scalar threshold.
    Compare {
        tag: String,
        op: CompareOp,
        threshold: f64,
    },
}

impl LadderContact {
    /// Evaluates continuity through this contact given current tag values.
    pub fn evaluate(&self, tags: &BTreeMap<String, f64>) -> bool {
        match self {
            Self::Xic { tag } => tags.get(tag).copied().unwrap_or(0.0) > 0.5,
            Self::Xio { tag } => tags.get(tag).copied().unwrap_or(0.0) <= 0.5,
            Self::Compare { tag, op, threshold } => {
                let val = tags.get(tag).copied().unwrap_or(0.0);
                op.evaluate(val, *threshold)
            }
        }
    }
}

/// Output coil instruction for Studio 5000 ladder logic rungs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LadderCoil {
    /// Output Energize `-( )-`: set tag to 1.0 when rung is energized, 0.0 when de-energized.
    Ote { tag: String },
    /// Output Latch `-(L)-`: set tag to 1.0 when rung is energized; stays 1.0 when de-energized.
    Otl { tag: String },
    /// Output Unlatch `-(U)-`: set tag to 0.0 when rung is energized.
    Otu { tag: String },
    /// Timer On-Delay `-[TON]-`: accumulates elapsed time up to preset.
    Ton {
        timer_tag: String,
        preset_ms: f64,
        accumulated_ms: f64,
    },
}

/// Evaluation result of a single ladder rung execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RungEvaluationResult {
    pub rung_index: usize,
    pub energized: bool,
    pub updated_tags: BTreeMap<String, f64>,
}

/// A single rung in the Studio 5000-style card back ladder logic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LadderRung {
    pub rung_index: usize,
    pub comment: String,
    pub contacts: Vec<LadderContact>,
    pub coils: Vec<LadderCoil>,
}

impl LadderRung {
    pub fn new(rung_index: usize, comment: impl Into<String>) -> Self {
        Self {
            rung_index,
            comment: comment.into(),
            contacts: Vec::new(),
            coils: Vec::new(),
        }
    }

    pub fn with_contact(mut self, contact: LadderContact) -> Self {
        self.contacts.push(contact);
        self
    }

    pub fn with_coil(mut self, coil: LadderCoil) -> Self {
        self.coils.push(coil);
        self
    }

    /// Evaluates rung continuity from the left power rail and computes output coil updates.
    pub fn evaluate(
        &self,
        tags: &BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> RungEvaluationResult {
        // Series contact continuity: all contacts must evaluate to true
        let energized = self.contacts.iter().all(|c| c.evaluate(tags));
        let mut updated_tags = BTreeMap::new();

        for coil in &self.coils {
            match coil {
                LadderCoil::Ote { tag } => {
                    updated_tags.insert(tag.clone(), if energized { 1.0 } else { 0.0 });
                }
                LadderCoil::Otl { tag } => {
                    if energized {
                        updated_tags.insert(tag.clone(), 1.0);
                    }
                }
                LadderCoil::Otu { tag } => {
                    if energized {
                        updated_tags.insert(tag.clone(), 0.0);
                    }
                }
                LadderCoil::Ton {
                    timer_tag,
                    preset_ms,
                    accumulated_ms,
                } => {
                    let mut accum = tags
                        .get(&format!("{timer_tag}.ACC"))
                        .copied()
                        .unwrap_or(*accumulated_ms);
                    if energized {
                        accum += delta_time_ms;
                        if accum > *preset_ms {
                            accum = *preset_ms;
                        }
                    } else {
                        accum = 0.0;
                    }
                    let done = if accum >= *preset_ms { 1.0 } else { 0.0 };
                    updated_tags.insert(format!("{timer_tag}.ACC"), accum);
                    updated_tags.insert(format!("{timer_tag}.DN"), done);
                }
            }
        }

        RungEvaluationResult {
            rung_index: self.rung_index,
            energized,
            updated_tags,
        }
    }
}

/// A complete card in the W101 Spellbook controller format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellbookCard {
    pub id: String,
    pub title: String,
    pub pip_cost: u32,
    pub accuracy_pct: u32,
    pub school: CardSchool,
    pub description_tokens: Vec<CardRuneToken>,
    pub face: CardFace,
    pub ladder_rungs: Vec<LadderRung>,
}

impl SpellbookCard {
    /// Creates a new Spellbook card with front face active.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        pip_cost: u32,
        accuracy_pct: u32,
        school: CardSchool,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            pip_cost: pip_cost.min(14),
            accuracy_pct: accuracy_pct.min(100),
            school,
            description_tokens: Vec::new(),
            face: CardFace::Front,
            ladder_rungs: Vec::new(),
        }
    }

    /// Flips the card between Front and Back face.
    pub fn flip(&mut self) {
        self.face = match self.face {
            CardFace::Front => CardFace::Back,
            CardFace::Back => CardFace::Front,
        };
    }

    /// Adds a rune token to the card description.
    pub fn add_token(&mut self, token: CardRuneToken) {
        self.description_tokens.push(token);
    }

    /// Adds a Studio 5000 ladder logic rung to the back face.
    pub fn add_rung(&mut self, rung: LadderRung) {
        self.ladder_rungs.push(rung);
    }

    /// Executes a sequential ladder scan for all rungs on the reverse side of this card.
    pub fn scan_ladder_logic(
        &self,
        tags: &mut BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> Vec<RungEvaluationResult> {
        let mut results = Vec::new();
        for rung in &self.ladder_rungs {
            let res = rung.evaluate(tags, delta_time_ms);
            for (k, v) in &res.updated_tags {
                tags.insert(k.clone(), *v);
            }
            results.push(res);
        }
        results
    }

    /// Converts a core Maelstrom `MacroCard` into a W101 `SpellbookCard`.
    pub fn from_macro_card(card: &MacroCard) -> Self {
        let mut spellbook_card = Self::new(
            card.id.to_string(),
            card.name.clone(),
            card.pip_cost as u32,
            card.default_enchantment
                .confidence_threshold
                .map_or(100, |c| (c * 100.0).round() as u32),
            CardSchool::from_automation_school(card.school),
        );

        match &card.payload {
            CardPayload::InputSequence(inputs) => {
                for input in inputs {
                    match input {
                        maelstrom_core::InputEvent::KeyDown { key_code } => {
                            spellbook_card.add_token(CardRuneToken::KeyPulse {
                                key: format!("VK_{key_code}"),
                                duration_ms: 100,
                            });
                        }
                        maelstrom_core::InputEvent::Sleep { duration_ms } => {
                            spellbook_card.add_token(CardRuneToken::RawText(format!(
                                "[Wait: {duration_ms}ms]"
                            )));
                        }
                        _ => {}
                    }
                }
            }
            CardPayload::SubDeck { deck_id } => {
                spellbook_card.add_token(CardRuneToken::SubDeckCall {
                    deck_id: deck_id.to_string(),
                });
            }
            CardPayload::McpFunction {
                tool_name,
                arguments_json,
            } => {
                spellbook_card.add_token(CardRuneToken::RawText(format!(
                    "[Tool: {tool_name} {arguments_json}]"
                )));
            }
            _ => {
                if !card.description.is_empty() {
                    spellbook_card.add_token(CardRuneToken::RawText(card.description.clone()));
                }
            }
        }

        // Add default supervisory safety rung to back of card
        let safety_rung = LadderRung::new(0, "Supervisory Safety & Latch Verification")
            .with_contact(LadderContact::Xio {
                tag: "supervisor.paused".into(),
            })
            .with_contact(LadderContact::Xic {
                tag: "target.foreground".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: format!("card.{}.authorized", card.name),
            });
        spellbook_card.add_rung(safety_rung);

        spellbook_card
    }
}

/// Navigation tabs along the top edge of the Spellbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellbookTab {
    Deck,
    Routines,
    Sensory,
    Locomotion,
    Supervisor,
}

impl SpellbookTab {
    pub const ALL: [Self; 5] = [
        Self::Deck,
        Self::Routines,
        Self::Sensory,
        Self::Locomotion,
        Self::Supervisor,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Deck => "Cards & Deck",
            Self::Routines => "Routines",
            Self::Sensory => "3x3 Reflex",
            Self::Locomotion => "Kinematics",
            Self::Supervisor => "Safety E-Stop",
        }
    }
}

/// Folio side selection for two-page spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSide {
    Left,
    Right,
}

/// Target element resolved by hit-testing against normalized coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum SpellbookHitTarget {
    CardBody {
        card_id: String,
        page_side: PageSide,
        slot_index: usize,
    },
    SettingsGear {
        card_id: String,
    },
    Tab(SpellbookTab),
    PrevPage,
    NextPage,
    CloseButton,
    SpiralSeal,
    FolioBackground,
    Outside,
}

/// Normalized layout geometry for the W101 Spellbook controller overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellbookFolioLayout {
    /// Overall outer folio bounding box in unit coordinates [0.0, 1.0].
    pub book_bounds: NormalizedRect,
    /// Left page bounding box.
    pub left_page_bounds: NormalizedRect,
    /// Right page bounding box.
    pub right_page_bounds: NormalizedRect,
    /// Number of card columns per page (default: 2).
    pub cols_per_page: usize,
    /// Number of card rows per page (default: 2).
    pub rows_per_page: usize,
}

impl Default for SpellbookFolioLayout {
    fn default() -> Self {
        Self::new_standard()
    }
}

impl SpellbookFolioLayout {
    /// Constructs a standard centered two-page W101 spellbook layout.
    pub fn new_standard() -> Self {
        // Centered 0.84 wide x 0.82 high folio
        let book_bounds = NormalizedRect::new(0.08, 0.09, 0.92, 0.91);
        let left_page_bounds = NormalizedRect::new(0.10, 0.17, 0.49, 0.87);
        let right_page_bounds = NormalizedRect::new(0.51, 0.17, 0.90, 0.87);

        Self {
            book_bounds,
            left_page_bounds,
            right_page_bounds,
            cols_per_page: 2,
            rows_per_page: 2,
        }
    }

    /// Normalized rectangle for the top-right close 'X' button.
    pub fn close_button_bounds(&self) -> NormalizedRect {
        NormalizedRect::new(
            self.book_bounds.u_max - 0.045,
            self.book_bounds.v_min + 0.015,
            self.book_bounds.u_max - 0.015,
            self.book_bounds.v_min + 0.055,
        )
    }

    /// Normalized rectangle for the top-left Maelstrom spiral seal icon.
    pub fn spiral_seal_bounds(&self) -> NormalizedRect {
        NormalizedRect::new(
            self.book_bounds.u_min + 0.015,
            self.book_bounds.v_min + 0.015,
            self.book_bounds.u_min + 0.055,
            self.book_bounds.v_min + 0.055,
        )
    }

    /// Normalized rectangle for category navigation tabs along the folio top ribbon.
    pub fn tab_bounds(&self, tab: SpellbookTab) -> NormalizedRect {
        let index = match tab {
            SpellbookTab::Deck => 0,
            SpellbookTab::Routines => 1,
            SpellbookTab::Sensory => 2,
            SpellbookTab::Locomotion => 3,
            SpellbookTab::Supervisor => 4,
        };
        let start_u = self.book_bounds.u_min + 0.08;
        let tab_width = 0.13;
        let spacing = 0.01;
        let u_min = start_u + (index as f32) * (tab_width + spacing);
        let u_max = u_min + tab_width;
        let v_min = self.book_bounds.v_min + 0.015;
        let v_max = v_min + 0.045;

        NormalizedRect::new(u_min, v_min, u_max, v_max)
    }

    /// Normalized rectangle for the previous page navigation arrow ('<').
    pub fn prev_page_bounds(&self) -> NormalizedRect {
        NormalizedRect::new(
            self.left_page_bounds.u_min + 0.01,
            self.left_page_bounds.v_max - 0.05,
            self.left_page_bounds.u_min + 0.05,
            self.left_page_bounds.v_max - 0.01,
        )
    }

    /// Normalized rectangle for the next page navigation arrow ('>').
    pub fn next_page_bounds(&self) -> NormalizedRect {
        NormalizedRect::new(
            self.right_page_bounds.u_max - 0.05,
            self.right_page_bounds.v_max - 0.05,
            self.right_page_bounds.u_max - 0.01,
            self.right_page_bounds.v_max - 0.01,
        )
    }

    /// Normalized slot rectangle for a card on either page.
    pub fn card_slot_bounds(&self, side: PageSide, row: usize, col: usize) -> NormalizedRect {
        let page_bounds = match side {
            PageSide::Left => self.left_page_bounds,
            PageSide::Right => self.right_page_bounds,
        };

        let margin_u = 0.015;
        let margin_v = 0.02;
        let avail_width = page_bounds.width() - (margin_u * 3.0);
        let avail_height = page_bounds.height() - 0.06 - (margin_v * 3.0);

        let card_w = avail_width / (self.cols_per_page as f32);
        let card_h = avail_height / (self.rows_per_page as f32);

        let u_min = page_bounds.u_min + margin_u + (col as f32) * (card_w + margin_u);
        let v_min = page_bounds.v_min + margin_v + (row as f32) * (card_h + margin_v);

        NormalizedRect::new(u_min, v_min, u_min + card_w, v_min + card_h)
    }

    /// Normalized bounding box for the settings gear icon in the upper-right corner of a card.
    pub fn card_settings_gear_bounds(card_rect: &NormalizedRect) -> NormalizedRect {
        let gear_size = 0.025;
        NormalizedRect::new(
            card_rect.u_max - gear_size - 0.005,
            card_rect.v_min + 0.005,
            card_rect.u_max - 0.005,
            card_rect.v_min + gear_size + 0.005,
        )
    }

    /// Evaluates which interactive spellbook component contains the given normalized coordinate.
    pub fn hit_test(
        &self,
        point: NormalizedPoint,
        left_cards: &[SpellbookCard],
        right_cards: &[SpellbookCard],
    ) -> SpellbookHitTarget {
        if !self.book_bounds.contains(point) {
            return SpellbookHitTarget::Outside;
        }

        // Close button check
        if self.close_button_bounds().contains(point) {
            return SpellbookHitTarget::CloseButton;
        }

        // Spiral seal check
        if self.spiral_seal_bounds().contains(point) {
            return SpellbookHitTarget::SpiralSeal;
        }

        // Tab checks
        for tab in SpellbookTab::ALL {
            if self.tab_bounds(tab).contains(point) {
                return SpellbookHitTarget::Tab(tab);
            }
        }

        // Pagination buttons check
        if self.prev_page_bounds().contains(point) {
            return SpellbookHitTarget::PrevPage;
        }
        if self.next_page_bounds().contains(point) {
            return SpellbookHitTarget::NextPage;
        }

        // Check left page cards
        let slots_per_page = self.cols_per_page * self.rows_per_page;
        for (i, card) in left_cards.iter().take(slots_per_page).enumerate() {
            let row = i / self.cols_per_page;
            let col = i % self.cols_per_page;
            let slot_rect = self.card_slot_bounds(PageSide::Left, row, col);

            if slot_rect.contains(point) {
                let gear_rect = Self::card_settings_gear_bounds(&slot_rect);
                if gear_rect.contains(point) {
                    return SpellbookHitTarget::SettingsGear {
                        card_id: card.id.clone(),
                    };
                }
                return SpellbookHitTarget::CardBody {
                    card_id: card.id.clone(),
                    page_side: PageSide::Left,
                    slot_index: i,
                };
            }
        }

        // Check right page cards
        for (i, card) in right_cards.iter().take(slots_per_page).enumerate() {
            let row = i / self.cols_per_page;
            let col = i % self.cols_per_page;
            let slot_rect = self.card_slot_bounds(PageSide::Right, row, col);

            if slot_rect.contains(point) {
                let gear_rect = Self::card_settings_gear_bounds(&slot_rect);
                if gear_rect.contains(point) {
                    return SpellbookHitTarget::SettingsGear {
                        card_id: card.id.clone(),
                    };
                }
                return SpellbookHitTarget::CardBody {
                    card_id: card.id.clone(),
                    page_side: PageSide::Right,
                    slot_index: i,
                };
            }
        }

        SpellbookHitTarget::FolioBackground
    }
}

/// A complete controller deck folio with multi-page navigation and active tab state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellbookFolio {
    pub active_tab: SpellbookTab,
    pub current_spread_index: usize,
    pub cards: Vec<SpellbookCard>,
    pub layout: SpellbookFolioLayout,
}

impl SpellbookFolio {
    pub fn new(cards: Vec<SpellbookCard>) -> Self {
        Self {
            active_tab: SpellbookTab::Deck,
            current_spread_index: 0,
            cards,
            layout: SpellbookFolioLayout::default(),
        }
    }

    /// Converts a core Maelstrom `Deck` into a multi-page `SpellbookFolio`.
    pub fn from_deck(deck: &maelstrom_core::Deck) -> Self {
        let cards = deck
            .cards
            .iter()
            .map(SpellbookCard::from_macro_card)
            .collect();
        Self::new(cards)
    }

    /// Cards displayed on the left page of the current two-page spread.
    pub fn left_page_cards(&self) -> &[SpellbookCard] {
        let per_page = self.layout.cols_per_page * self.layout.rows_per_page;
        let start = self.current_spread_index * per_page * 2;
        if start >= self.cards.len() {
            return &[];
        }
        let end = (start + per_page).min(self.cards.len());
        &self.cards[start..end]
    }

    /// Cards displayed on the right page of the current two-page spread.
    pub fn right_page_cards(&self) -> &[SpellbookCard] {
        let per_page = self.layout.cols_per_page * self.layout.rows_per_page;
        let start = (self.current_spread_index * per_page * 2) + per_page;
        if start >= self.cards.len() {
            return &[];
        }
        let end = (start + per_page).min(self.cards.len());
        &self.cards[start..end]
    }

    /// Total number of two-page spreads needed for the cards.
    pub fn total_spreads(&self) -> usize {
        let per_spread = self.layout.cols_per_page * self.layout.rows_per_page * 2;
        if per_spread == 0 || self.cards.is_empty() {
            1
        } else {
            (self.cards.len() + per_spread - 1) / per_spread
        }
    }

    /// Advances to the next page spread if available.
    pub fn next_spread(&mut self) -> bool {
        if self.current_spread_index + 1 < self.total_spreads() {
            self.current_spread_index += 1;
            true
        } else {
            false
        }
    }

    /// Returns to the previous page spread if available.
    pub fn prev_spread(&mut self) -> bool {
        if self.current_spread_index > 0 {
            self.current_spread_index -= 1;
            true
        } else {
            false
        }
    }

    /// Dispatches a hit-test and updates card face toggles if a settings gear was clicked.
    pub fn handle_click(&mut self, point: NormalizedPoint) -> SpellbookHitTarget {
        let left = self.left_page_cards().to_vec();
        let right = self.right_page_cards().to_vec();
        let hit = self.layout.hit_test(point, &left, &right);

        match &hit {
            SpellbookHitTarget::SettingsGear { card_id } => {
                if let Some(card) = self.cards.iter_mut().find(|c| c.id == *card_id) {
                    card.flip();
                }
            }
            SpellbookHitTarget::Tab(tab) => {
                self.active_tab = *tab;
            }
            SpellbookHitTarget::NextPage => {
                self.next_spread();
            }
            SpellbookHitTarget::PrevPage => {
                self.prev_spread();
            }
            _ => {}
        }

        hit
    }

    /// Executes a sequential Studio 5000-style ladder logic scan cycle across all active cards.
    /// Evaluates contact continuity and updates live tags in the tag database.
    pub fn scan_ladder_logic(
        &self,
        tags: &mut BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> Vec<RungEvaluationResult> {
        let mut results = Vec::new();
        for card in &self.cards {
            let card_results = card.scan_ladder_logic(tags, delta_time_ms);
            results.extend(card_results);
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::{
        AutomationSchool, CardEnchantment, CardPayload, ExecutionMode, MacroCard, Uuid,
    };

    #[test]
    fn test_card_school_colors_and_mapping() {
        let combat_school = CardSchool::from_automation_school(AutomationSchool::Combat);
        assert_eq!(combat_school.color_hex(), "#BF360C");
        assert_eq!(combat_school.title(), "Combat Automation");

        let nav_school = CardSchool::from_automation_school(AutomationSchool::Navigation);
        assert_eq!(nav_school.color_hex(), "#B27D26");

        let fire = CardSchool::Fire;
        assert_eq!(fire.color_hex(), "#D63312");
        assert_eq!(fire.title(), "Fire");
    }

    #[test]
    fn test_card_rune_token_formatting() {
        let pulse = CardRuneToken::KeyPulse {
            key: "W".into(),
            duration_ms: 250,
        };
        assert_eq!(pulse.to_markup(), "[KeyPulse: W (250ms)]");

        let turn = CardRuneToken::TurnHeading { degrees: 45.0 };
        assert_eq!(turn.to_markup(), "[Turn: +45.0°]");

        let cast = CardRuneToken::CastCombatCard {
            card_name: "Storm Shark".into(),
            pip_cost: 3,
        };
        assert_eq!(cast.to_markup(), "[Cast: Storm Shark (3p)]");
    }

    #[test]
    fn test_ladder_logic_rung_continuity_and_coils() {
        let rung = LadderRung::new(0, "Combat Engagement Logic")
            .with_contact(LadderContact::Xic {
                tag: "combat.active".into(),
            })
            .with_contact(LadderContact::Xio {
                tag: "supervisor.paused".into(),
            })
            .with_contact(LadderContact::Compare {
                tag: "player.health_pct".into(),
                op: CompareOp::Greater,
                threshold: 25.0,
            })
            .with_coil(LadderCoil::Ote {
                tag: "plan.engage".into(),
            })
            .with_coil(LadderCoil::Otl {
                tag: "combat.entered_latch".into(),
            });

        // 1. All conditions satisfied -> Energized
        let mut tags = BTreeMap::new();
        tags.insert("combat.active".into(), 1.0);
        tags.insert("supervisor.paused".into(), 0.0);
        tags.insert("player.health_pct".into(), 80.0);

        let result = rung.evaluate(&tags, 16.0);
        assert!(result.energized);
        assert_eq!(result.updated_tags.get("plan.engage"), Some(&1.0));
        assert_eq!(result.updated_tags.get("combat.entered_latch"), Some(&1.0));

        // 2. Health drops below threshold -> De-energized
        tags.insert("player.health_pct".into(), 20.0);
        let result2 = rung.evaluate(&tags, 16.0);
        assert!(!result2.energized);
        assert_eq!(result2.updated_tags.get("plan.engage"), Some(&0.0));
        // OTL coil only sets to 1.0 when energized, so it is not in updated_tags when false
        assert_eq!(result2.updated_tags.get("combat.entered_latch"), None);
    }

    #[test]
    fn test_timer_on_delay_ton_accumulation() {
        let rung = LadderRung::new(1, "Post-Move Quiet Timer")
            .with_contact(LadderContact::Xic {
                tag: "motion.quiet".into(),
            })
            .with_coil(LadderCoil::Ton {
                timer_tag: "T4:0".into(),
                preset_ms: 100.0,
                accumulated_ms: 0.0,
            });

        let mut tags = BTreeMap::new();
        tags.insert("motion.quiet".into(), 1.0);

        // Step 1: 40ms delta -> Accum = 40, DN = 0
        let res1 = rung.evaluate(&tags, 40.0);
        assert!(res1.energized);
        assert_eq!(res1.updated_tags.get("T4:0.ACC"), Some(&40.0));
        assert_eq!(res1.updated_tags.get("T4:0.DN"), Some(&0.0));

        // Step 2: 70ms delta from 40ms -> Accum = 100 (clamped to preset), DN = 1
        let mut rung2 = rung.clone();
        if let LadderCoil::Ton {
            ref mut accumulated_ms,
            ..
        } = rung2.coils[0]
        {
            *accumulated_ms = 40.0;
        }
        let res2 = rung2.evaluate(&tags, 70.0);
        assert!(res2.energized);
        assert_eq!(res2.updated_tags.get("T4:0.ACC"), Some(&100.0));
        assert_eq!(res2.updated_tags.get("T4:0.DN"), Some(&1.0));
    }

    #[test]
    fn test_spellbook_card_flip_face_toggle() {
        let mut card = SpellbookCard::new("card-1", "Firecat", 1, 75, CardSchool::Fire);
        assert_eq!(card.face, CardFace::Front);

        card.flip();
        assert_eq!(card.face, CardFace::Back);

        card.flip();
        assert_eq!(card.face, CardFace::Front);
    }

    #[test]
    fn test_macro_card_to_spellbook_card_conversion() {
        let macro_card = MacroCard {
            id: Uuid::new_v4(),
            name: "Locomotion Pulse W".into(),
            school: AutomationSchool::Navigation,
            pip_cost: 0,
            description: "Move forward 200ms".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::InputSequence(vec![
                maelstrom_core::InputEvent::KeyDown { key_code: 0x57 },
                maelstrom_core::InputEvent::Sleep { duration_ms: 200 },
            ]),
            default_enchantment: CardEnchantment {
                confidence_threshold: Some(0.95),
                ..Default::default()
            },
        };

        let card = SpellbookCard::from_macro_card(&macro_card);
        assert_eq!(card.title, "Locomotion Pulse W");
        assert_eq!(card.pip_cost, 0);
        assert_eq!(card.accuracy_pct, 95);
        assert_eq!(
            card.school,
            CardSchool::Automation(AutomationSchool::Navigation)
        );
        assert_eq!(card.description_tokens.len(), 2);
        assert_eq!(card.ladder_rungs.len(), 1);
        assert_eq!(
            card.ladder_rungs[0].comment,
            "Supervisory Safety & Latch Verification"
        );
    }

    #[test]
    fn test_folio_layout_geometry_and_hit_testing() {
        let layout = SpellbookFolioLayout::new_standard();

        // 1. Outside click
        let outside = NormalizedPoint::new_clamped(0.01, 0.01);
        assert_eq!(
            layout.hit_test(outside, &[], &[]),
            SpellbookHitTarget::Outside
        );

        // 2. Tab click
        let tab_rect = layout.tab_bounds(SpellbookTab::Sensory);
        let tab_pt = tab_rect.center();
        assert_eq!(
            layout.hit_test(tab_pt, &[], &[]),
            SpellbookHitTarget::Tab(SpellbookTab::Sensory)
        );

        // 3. Close button click
        let close_rect = layout.close_button_bounds();
        let close_pt = close_rect.center();
        assert_eq!(
            layout.hit_test(close_pt, &[], &[]),
            SpellbookHitTarget::CloseButton
        );

        // 4. Card body vs settings gear click
        let card1 = SpellbookCard::new("card-101", "Storm Blade", 1, 100, CardSchool::Storm);
        let slot_rect = layout.card_slot_bounds(PageSide::Left, 0, 0);

        // Center of card body
        let card_center = slot_rect.center();
        assert_eq!(
            layout.hit_test(card_center, &[card1.clone()], &[]),
            SpellbookHitTarget::CardBody {
                card_id: "card-101".into(),
                page_side: PageSide::Left,
                slot_index: 0,
            }
        );

        // Gear icon in upper corner of card
        let gear_rect = SpellbookFolioLayout::card_settings_gear_bounds(&slot_rect);
        let gear_pt = gear_rect.center();
        assert_eq!(
            layout.hit_test(gear_pt, &[card1], &[]),
            SpellbookHitTarget::SettingsGear {
                card_id: "card-101".into(),
            }
        );
    }

    #[test]
    fn test_spellbook_folio_pagination_and_interactive_click() {
        let cards: Vec<SpellbookCard> = (0..10)
            .map(|i| {
                SpellbookCard::new(
                    format!("card-{}", i),
                    format!("Card {}", i),
                    (i as u32) % 5,
                    85,
                    CardSchool::Balance,
                )
            })
            .collect();

        let mut folio = SpellbookFolio::new(cards);
        // 2 cols x 2 rows = 4 cards per page -> 8 cards per two-page spread.
        // 10 cards require 2 spreads.
        assert_eq!(folio.total_spreads(), 2);
        assert_eq!(folio.current_spread_index, 0);
        assert_eq!(folio.left_page_cards().len(), 4);
        assert_eq!(folio.right_page_cards().len(), 4);

        // Click next spread
        assert!(folio.next_spread());
        assert_eq!(folio.current_spread_index, 1);
        assert_eq!(folio.left_page_cards().len(), 2);
        assert_eq!(folio.right_page_cards().len(), 0);

        // Click gear on card-8 (which is in left page slot 0 of spread 1)
        assert_eq!(folio.cards[8].face, CardFace::Front);
        let slot_rect = folio.layout.card_slot_bounds(PageSide::Left, 0, 0);
        let gear_rect = SpellbookFolioLayout::card_settings_gear_bounds(&slot_rect);
        let hit = folio.handle_click(gear_rect.center());

        assert_eq!(
            hit,
            SpellbookHitTarget::SettingsGear {
                card_id: "card-8".into()
            }
        );
        // Card face is toggled to Back!
        assert_eq!(folio.cards[8].face, CardFace::Back);
    }

    #[test]
    fn test_spellbook_folio_ladder_scan_execution() {
        let mut card1 = SpellbookCard::new("c1", "Heal Routine", 2, 100, CardSchool::Life);
        let rung1 = LadderRung::new(0, "Health Below Threshold Trigger")
            .with_contact(LadderContact::Compare {
                tag: "player.health_pct".into(),
                op: CompareOp::Less,
                threshold: 0.35,
            })
            .with_coil(LadderCoil::Ote {
                tag: "action.cast_heal".into(),
            });
        card1.add_rung(rung1);

        let mut card2 = SpellbookCard::new("c2", "Combat Guard", 0, 100, CardSchool::Fire);
        let rung2 = LadderRung::new(1, "Combat Latch")
            .with_contact(LadderContact::Xic {
                tag: "game.in_combat".into(),
            })
            .with_coil(LadderCoil::Otl {
                tag: "state.combat_latched".into(),
            });
        card2.add_rung(rung2);

        let folio = SpellbookFolio::new(vec![card1, card2]);

        let mut tags = BTreeMap::new();
        tags.insert("player.health_pct".to_string(), 0.25);
        tags.insert("game.in_combat".to_string(), 1.0);

        let results = folio.scan_ladder_logic(&mut tags, 50.0);
        assert_eq!(results.len(), 2);
        assert!(results[0].energized);
        assert!(results[1].energized);

        assert_eq!(tags.get("action.cast_heal"), Some(&1.0));
        assert_eq!(tags.get("state.combat_latched"), Some(&1.0));
    }
}
