//! `potion_motion_board`: Pure-Rust Potion Motion rectangular board evaluator and move planner.
//!
//! Unifies the offline Python solver (`tools/potion_motion_board.py`) and native C# solver
//! (`ProjectMaelstrom/ProjectMaelstrom/Utilities/PotionMotionBoard.cs`) inside the `maelstrom-w101`
//! kernel crate (`no_std` + `alloc`, zero I/O, zero ambient state, zero desktop input).
//!
//! Enforces `tools/fixtures/potion_motion/board-schema-v1.json` dimension bounds (`1..=16`) and
//! fail-closed validation (rejects empty, ragged, or oversized grids and negative displacement
//! limits). Never treats unknown/empty/placeholder cells as matching colors.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.minigame.potion-motion-solve",
        inputs: &["board-rows"],
        outputs: &["move-proposal"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeSet, VecDeque};
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use serde::{Deserialize, Serialize};

/// Maximum board dimension permitted by `tools/fixtures/potion_motion/board-schema-v1.json`.
pub const MAX_BOARD_DIMENSION: usize = 16;

/// Default minimum 4-connected group size that forms a Potion Motion match.
pub const DEFAULT_MIN_MATCH_SIZE: usize = 3;

/// Tokens that represent unobserved, empty, or placeholder cells and therefore never match.
pub const UNKNOWN_CELL_TOKENS: &[&str] = &["unknown", "empty", "none", "", "?"];

/// Errors returned when constructing a [`PotionMotionBoard`] or querying invalid coordinates/limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PotionMotionBoardError {
    /// Grid has zero rows or columns, or exceeds [`MAX_BOARD_DIMENSION`].
    InvalidDimensions {
        /// Observed row count.
        rows: usize,
        /// Observed column count of the first row (0 when grid is empty).
        cols: usize,
    },
    /// A row had a different column count than row 0.
    RaggedRow {
        /// Zero-based offending row index.
        row_index: usize,
        /// Column count established by row 0.
        expected_cols: usize,
        /// Column count observed on `row_index`.
        actual_cols: usize,
    },
    /// Requested cell coordinate is outside the board bounds.
    CellOutOfBounds {
        /// Requested row index.
        row: usize,
        /// Requested column index.
        col: usize,
        /// Board row count.
        rows: usize,
        /// Board column count.
        cols: usize,
    },
    /// Requested row or column index for a slide is outside the board bounds.
    AxisIndexOutOfBounds {
        /// Axis being shifted.
        axis: PotionMotionMoveAxis,
        /// Requested zero-based line index.
        index: usize,
        /// Valid count along that axis (`rows` for row slides, `cols` for column slides).
        axis_len: usize,
    },
    /// Caller supplied a negative `max_displacement` bound.
    NegativeMaxDisplacement {
        /// Rejected negative bound.
        max_displacement: i32,
    },
}

impl fmt::Display for PotionMotionBoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { rows, cols } => write!(
                f,
                "board dimensions ({rows}x{cols}) must each be between 1 and {MAX_BOARD_DIMENSION}"
            ),
            Self::RaggedRow {
                row_index,
                expected_cols,
                actual_cols,
            } => write!(
                f,
                "row {row_index} length {actual_cols} does not match expected column count {expected_cols}"
            ),
            Self::CellOutOfBounds {
                row,
                col,
                rows,
                cols,
            } => write!(f, "cell ({row}, {col}) out of bounds ({rows}x{cols})"),
            Self::AxisIndexOutOfBounds {
                axis,
                index,
                axis_len,
            } => write!(
                f,
                "{} index {index} out of range [0, {})",
                axis.as_str(),
                axis_len
            ),
            Self::NegativeMaxDisplacement { max_displacement } => {
                write!(f, "max_displacement must be non-negative, got {max_displacement}")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for PotionMotionBoardError {}

/// Axis along which a Potion Motion line slide occurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PotionMotionMoveAxis {
    /// Vertical column slide (positive displacement moves cells downward).
    Column,
    /// Horizontal row slide (positive displacement moves cells rightward).
    Row,
}

impl PotionMotionMoveAxis {
    /// Canonical lowercase wire string (`"column"` or `"row"`), matching both C# and Python.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Column => "column",
            Self::Row => "row",
        }
    }
}

/// Fill token written into vacated slots during a non-wrapping slide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonWrappingSlideFill {
    /// Matches C# `PotionMotionBoard.ApplySlide` (`"empty"`).
    Empty,
    /// Matches Python `PotionMotionBoard.shift_row` / `shift_col` (`"unknown"`).
    Unknown,
}

impl NonWrappingSlideFill {
    const fn token(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Unknown => "unknown",
        }
    }
}

/// Single candidate move ranked by the native C# parity planner (`FindBestMove` / `FindRefillMove`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PotionMotionMove {
    /// Slide axis (`"column"` or `"row"`).
    pub move_type: PotionMotionMoveAxis,
    /// Zero-based row or column index being shifted.
    pub index: usize,
    /// Signed cell displacement (positive = right for rows, down for columns).
    pub displacement: i32,
    /// Heuristic match score (`10 * cells + 5 * sum(group_len - 3)`).
    pub score: i32,
    /// Total count of cells participating in matched groups.
    pub matched_cell_count: usize,
    /// Whether the slide wrapped around board edges.
    pub allow_wrapping: bool,
}

impl PotionMotionMove {
    /// Priority tuple matching C# `PotionMotionBoard.Priority`:
    /// higher score, then higher matched cell count, then shorter absolute travel.
    fn priority(&self) -> (i32, usize, i32) {
        (
            self.score,
            self.matched_cell_count,
            -self.displacement.abs(),
        )
    }
}

/// Detailed move proposal matching Python `tools/potion_motion_board.py::MoveProposal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PotionMotionProposal {
    /// Slide axis (`"column"` or `"row"`).
    pub move_type: PotionMotionMoveAxis,
    /// Zero-based row or column index being shifted.
    pub index: usize,
    /// Signed cell displacement.
    pub displacement: i32,
    /// Heuristic match score.
    pub score: i32,
    /// Total count of matched cells across all groups.
    pub matched_cell_count: usize,
    /// Number of distinct 4-connected matched groups.
    pub group_count: usize,
    /// Sorted coordinate lists `(row, col)` for each matched group.
    pub groups: Vec<Vec<(usize, usize)>>,
    /// Whether the slide wrapped around board edges.
    pub allow_wrapping: bool,
}

/// Immutable rectangular Potion Motion board with normalized lowercase color tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PotionMotionBoard {
    rows: usize,
    cols: usize,
    grid: Vec<Vec<String>>,
}

impl PotionMotionBoard {
    /// Constructs a validated board, normalizing cell labels via trim + lowercase.
    ///
    /// Enforces `1..=MAX_BOARD_DIMENSION` on both axes and identical column count on every row.
    pub fn new<R, S>(grid: &[R]) -> Result<Self, PotionMotionBoardError>
    where
        R: AsRef<[S]>,
        S: AsRef<str>,
    {
        let rows = grid.len();
        let cols = grid.first().map(|r| r.as_ref().len()).unwrap_or(0);
        if rows == 0 || cols == 0 || rows > MAX_BOARD_DIMENSION || cols > MAX_BOARD_DIMENSION {
            return Err(PotionMotionBoardError::InvalidDimensions { rows, cols });
        }

        let mut normalized = Vec::with_capacity(rows);
        for (row_index, row) in grid.iter().enumerate() {
            let cells = row.as_ref();
            if cells.len() != cols {
                return Err(PotionMotionBoardError::RaggedRow {
                    row_index,
                    expected_cols: cols,
                    actual_cols: cells.len(),
                });
            }
            let mut norm_row = Vec::with_capacity(cols);
            for cell in cells {
                norm_row.push(normalize_cell(cell.as_ref()));
            }
            normalized.push(norm_row);
        }

        Ok(Self {
            rows,
            cols,
            grid: normalized,
        })
    }

    /// Convenience constructor parsing compact `/`-delimited single-character rows (e.g. `"rgb/bgr/gry"`).
    ///
    /// Matches the compact board notation used across the C# Potion Motion test suite.
    pub fn from_compact_rows(spec: &str) -> Result<Self, PotionMotionBoardError> {
        let parsed: Vec<Vec<String>> = spec
            .split('/')
            .map(|row| row.chars().map(|ch| ch.to_string()).collect())
            .collect();
        Self::new(&parsed)
    }

    /// Number of rows in the board.
    pub const fn rows(&self) -> usize {
        self.rows
    }

    /// Number of columns in the board.
    pub const fn cols(&self) -> usize {
        self.cols
    }

    /// Returns the normalized cell label at `(row, col)`.
    pub fn get_cell(&self, row: usize, col: usize) -> Result<&str, PotionMotionBoardError> {
        if row < self.rows && col < self.cols {
            Ok(self.grid[row][col].as_str())
        } else {
            Err(PotionMotionBoardError::CellOutOfBounds {
                row,
                col,
                rows: self.rows,
                cols: self.cols,
            })
        }
    }

    /// Returns a cloned 2D vector representation of the normalized grid.
    pub fn to_grid(&self) -> Vec<Vec<String>> {
        self.grid.clone()
    }

    /// Finds all 4-connected groups of at least `min_size` identical non-unknown cells.
    ///
    /// Diagonal contact does not count; bent L/T/cross shapes do. Each group's coordinates and the
    /// outer group list are sorted in deterministic row-major `(row, col)` order.
    pub fn find_connected_groups(&self, min_size: usize) -> Vec<Vec<(usize, usize)>> {
        let mut visited = vec![vec![false; self.cols]; self.rows];
        let mut groups = Vec::new();
        let mut queue = VecDeque::new();

        for r in 0..self.rows {
            for c in 0..self.cols {
                if visited[r][c] {
                    continue;
                }
                let color = self.grid[r][c].as_str();
                if is_unknown_token(color) {
                    visited[r][c] = true;
                    continue;
                }

                visited[r][c] = true;
                queue.clear();
                queue.push_back((r, c));
                let mut component = Vec::new();

                while let Some((cr, cc)) = queue.pop_front() {
                    component.push((cr, cc));

                    let neighbors = [
                        cr.checked_sub(1).map(|nr| (nr, cc)),
                        (cr + 1 < self.rows).then_some((cr + 1, cc)),
                        cc.checked_sub(1).map(|nc| (cr, nc)),
                        (cc + 1 < self.cols).then_some((cr, cc + 1)),
                    ];
                    for neighbor in neighbors.into_iter().flatten() {
                        let (nr, nc) = neighbor;
                        if !visited[nr][nc] && self.grid[nr][nc] == color {
                            visited[nr][nc] = true;
                            queue.push_back((nr, nc));
                        }
                    }
                }

                if component.len() >= min_size {
                    component.sort_unstable();
                    groups.push(component);
                }
            }
        }

        groups.sort_unstable_by_key(|group| {
            group.first().copied().unwrap_or((usize::MAX, usize::MAX))
        });
        groups
    }

    /// Finds all 4-connected match groups using [`DEFAULT_MIN_MATCH_SIZE`] (`3`).
    pub fn find_matches(&self) -> Vec<Vec<(usize, usize)>> {
        self.find_connected_groups(DEFAULT_MIN_MATCH_SIZE)
    }

    /// Evaluates the board score and matched groups using the shared heuristic:
    /// `sum(len(g) * 10 + (len(g) - 3) * 5)`.
    pub fn evaluate_board(&self, min_size: usize) -> (i32, Vec<Vec<(usize, usize)>>) {
        let groups = self.find_connected_groups(min_size);
        let score = score_groups(&groups);
        (score, groups)
    }

    /// Simulates sliding a single row horizontally (positive = right), filling vacated non-wrapping
    /// cells with `"empty"` (C# `ApplyRowSlide` parity).
    pub fn apply_row_slide(
        &self,
        row_index: usize,
        displacement: i32,
        allow_wrapping: bool,
    ) -> Result<Self, PotionMotionBoardError> {
        let (board, _) = self.apply_slide_inner(
            row_index,
            displacement,
            allow_wrapping,
            PotionMotionMoveAxis::Row,
            NonWrappingSlideFill::Empty,
        )?;
        Ok(board)
    }

    /// Simulates sliding a single column vertically (positive = down), filling vacated non-wrapping
    /// cells with `"empty"` (C# `ApplyColumnSlide` parity).
    pub fn apply_column_slide(
        &self,
        column_index: usize,
        displacement: i32,
        allow_wrapping: bool,
    ) -> Result<Self, PotionMotionBoardError> {
        let (board, _) = self.apply_slide_inner(
            column_index,
            displacement,
            allow_wrapping,
            PotionMotionMoveAxis::Column,
            NonWrappingSlideFill::Empty,
        )?;
        Ok(board)
    }

    /// Simulates shifting a single row horizontally, filling vacated non-wrapping cells with
    /// `"unknown"` (Python `shift_row` parity).
    pub fn shift_row(
        &self,
        row_index: usize,
        delta: i32,
        allow_wrapping: bool,
    ) -> Result<Self, PotionMotionBoardError> {
        let (board, _) = self.apply_slide_inner(
            row_index,
            delta,
            allow_wrapping,
            PotionMotionMoveAxis::Row,
            NonWrappingSlideFill::Unknown,
        )?;
        Ok(board)
    }

    /// Simulates shifting a single column vertically, filling vacated non-wrapping cells with
    /// `"unknown"` (Python `shift_col` parity).
    pub fn shift_col(
        &self,
        col_index: usize,
        delta: i32,
        allow_wrapping: bool,
    ) -> Result<Self, PotionMotionBoardError> {
        let (board, _) = self.apply_slide_inner(
            col_index,
            delta,
            allow_wrapping,
            PotionMotionMoveAxis::Column,
            NonWrappingSlideFill::Unknown,
        )?;
        Ok(board)
    }

    /// Finds the highest-priority single move matching C# `PotionMotionBoard.FindBestMove`.
    ///
    /// Returns `Ok(None)` when the board already has visible matches that must settle first, or
    /// when `max_displacement == Some(0)`, or when no non-excluded move produces a match.
    pub fn find_best_move(
        &self,
        allow_wrapping: bool,
        max_displacement: Option<i32>,
        excluded: Option<&BTreeSet<PotionMotionMove>>,
    ) -> Result<Option<PotionMotionMove>, PotionMotionBoardError> {
        if let Some(limit) = max_displacement {
            if limit < 0 {
                return Err(PotionMotionBoardError::NegativeMaxDisplacement {
                    max_displacement: limit,
                });
            }
        }
        if !self.find_matches().is_empty() {
            return Ok(None);
        }

        let mut best: Option<PotionMotionMove> = None;
        for candidate in self.scoring_moves(allow_wrapping, max_displacement) {
            if excluded.is_some_and(|set| set.contains(&candidate)) {
                continue;
            }
            // Strict `>` retains the first candidate in enumeration order on ties, matching .NET MaxBy.
            if best
                .as_ref()
                .is_none_or(|current| candidate.priority() > current.priority())
            {
                best = Some(candidate);
            }
        }
        Ok(best)
    }

    /// Plans a wrapping refill-aware move matching C# `PotionMotionBoard.FindRefillMove`.
    ///
    /// Keeps the immediate best swipe when it preserves at least one visible continuation after
    /// clearing matches and applying gravity; otherwise prefers a scoring alternative with at least
    /// two independent continuation lines (falling back to a single-line backup, then the immediate
    /// best move). Vacated top cells after gravity are marked `"unknown"` and never invent matches.
    pub fn find_refill_move(
        &self,
        excluded: Option<&BTreeSet<PotionMotionMove>>,
    ) -> Option<PotionMotionMove> {
        if !self.find_matches().is_empty() {
            return None;
        }

        let mut ranked: Vec<PotionMotionMove> = self
            .scoring_moves(true, None)
            .into_iter()
            .filter(|m| !excluded.is_some_and(|set| set.contains(m)))
            .collect();
        // Stable descending sort on Priority preserves ScoringMoves order on ties (matching LINQ OrderByDescending).
        ranked.sort_by_key(|candidate| core::cmp::Reverse(candidate.priority()));

        let mut first: Option<PotionMotionMove> = None;
        let mut backup: Option<PotionMotionMove> = None;
        let mut tried: BTreeSet<(PotionMotionMoveAxis, usize, i32)> = BTreeSet::new();

        for candidate in ranked {
            if let Some(ref b) = backup {
                if (candidate.score, candidate.matched_cell_count)
                    != (b.score, b.matched_cell_count)
                {
                    break;
                }
            }
            let length = match candidate.move_type {
                PotionMotionMoveAxis::Column => self.rows as i32,
                PotionMotionMoveAxis::Row => self.cols as i32,
            };
            let rotation = candidate.displacement.rem_euclid(length);
            if !tried.insert((candidate.move_type, candidate.index, rotation)) {
                continue;
            }

            if first.is_none() {
                first = Some(candidate.clone());
            }

            let is_first = first.as_ref() == Some(&candidate);
            let shifted = match self.apply_slide_inner(
                candidate.index,
                candidate.displacement,
                true,
                candidate.move_type,
                NonWrappingSlideFill::Empty,
            ) {
                Ok((board, _)) => board,
                Err(_) => continue,
            };
            let remaining = shifted.after_visible_clears();
            let needed = if is_first { 1 } else { 2 };
            let mut distinct_lines: BTreeSet<(PotionMotionMoveAxis, usize)> = BTreeSet::new();
            for next_move in remaining.scoring_moves(true, None) {
                distinct_lines.insert((next_move.move_type, next_move.index));
                if distinct_lines.len() >= needed {
                    break;
                }
            }
            let lines = distinct_lines.len();
            if lines == 0 {
                continue;
            }
            if is_first || lines >= 2 {
                return Some(candidate);
            }
            if backup.is_none() {
                backup = Some(candidate);
            }
        }

        backup.or(first)
    }

    /// Exhaustively simulates all non-zero single row and column shifts and returns the top
    /// `limit` proposals in the order of Python `tools/potion_motion_board.py::find_best_moves`.
    ///
    /// As in C#, a `max_displacement` of zero yields nothing and a larger one is clamped to the line
    /// length minus one. Python reads zero as unlimited and does not clamp.
    pub fn find_best_moves(
        &self,
        allow_wrapping: bool,
        limit: usize,
        max_displacement: Option<usize>,
    ) -> Vec<PotionMotionProposal> {
        let mut proposals = Vec::new();
        let cap = |line: usize| {
            let longest = line.saturating_sub(1);
            max_displacement.map_or(longest, |wanted| wanted.min(longest)) as i32
        };
        let max_row_disp = cap(self.cols);
        let max_col_disp = cap(self.rows);

        // 1. Row moves
        for r in 0..self.rows {
            for delta in -max_row_disp..=max_row_disp {
                if delta == 0 {
                    continue;
                }
                if let Ok((shifted, _)) = self.apply_slide_inner(
                    r,
                    delta,
                    allow_wrapping,
                    PotionMotionMoveAxis::Row,
                    NonWrappingSlideFill::Unknown,
                ) {
                    let (score, groups) = shifted.evaluate_board(DEFAULT_MIN_MATCH_SIZE);
                    if score > 0 {
                        let matched_cell_count = groups.iter().map(Vec::len).sum();
                        proposals.push(PotionMotionProposal {
                            move_type: PotionMotionMoveAxis::Row,
                            index: r,
                            displacement: delta,
                            score,
                            matched_cell_count,
                            group_count: groups.len(),
                            groups,
                            allow_wrapping,
                        });
                    }
                }
            }
        }

        // 2. Column moves
        for c in 0..self.cols {
            for delta in -max_col_disp..=max_col_disp {
                if delta == 0 {
                    continue;
                }
                if let Ok((shifted, _)) = self.apply_slide_inner(
                    c,
                    delta,
                    allow_wrapping,
                    PotionMotionMoveAxis::Column,
                    NonWrappingSlideFill::Unknown,
                ) {
                    let (score, groups) = shifted.evaluate_board(DEFAULT_MIN_MATCH_SIZE);
                    if score > 0 {
                        let matched_cell_count = groups.iter().map(Vec::len).sum();
                        proposals.push(PotionMotionProposal {
                            move_type: PotionMotionMoveAxis::Column,
                            index: c,
                            displacement: delta,
                            score,
                            matched_cell_count,
                            group_count: groups.len(),
                            groups,
                            allow_wrapping,
                        });
                    }
                }
            }
        }

        // Matches Python sort key: (-score, -matched_cell_count, move_type, index, displacement),
        // where "column" < "row" lexicographically (matching PotionMotionMoveAxis Ord).
        proposals.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.matched_cell_count.cmp(&a.matched_cell_count))
                .then_with(|| a.move_type.as_str().cmp(b.move_type.as_str()))
                .then_with(|| a.index.cmp(&b.index))
                .then_with(|| a.displacement.cmp(&b.displacement))
        });

        proposals.truncate(limit);
        proposals
    }

    /// Simulates clearing visible matches and settling remaining bottles downward under gravity,
    /// filling vacated top slots with `"unknown"` until no visible matches remain.
    pub fn after_visible_clears(&self) -> Self {
        let mut board = self.clone();
        let mut groups = board.find_matches();
        while !groups.is_empty() {
            let mut cleared = vec![vec![false; board.cols]; board.rows];
            for group in &groups {
                for &(r, c) in group {
                    cleared[r][c] = true;
                }
            }

            let mut next_grid = board.grid.clone();
            for c in 0..board.cols {
                let mut dest = board.rows;
                for r in (0..board.rows).rev() {
                    if !cleared[r][c] {
                        dest -= 1;
                        next_grid[dest][c] = board.grid[r][c].clone();
                    }
                }
                while dest > 0 {
                    dest -= 1;
                    next_grid[dest][c] = "unknown".to_string();
                }
            }
            board = Self {
                rows: board.rows,
                cols: board.cols,
                grid: next_grid,
            };
            groups = board.find_matches();
        }
        board
    }

    fn apply_slide_inner(
        &self,
        index: usize,
        displacement: i32,
        allow_wrapping: bool,
        axis: PotionMotionMoveAxis,
        fill: NonWrappingSlideFill,
    ) -> Result<(Self, bool), PotionMotionBoardError> {
        let is_column = matches!(axis, PotionMotionMoveAxis::Column);
        let axis_len = if is_column { self.cols } else { self.rows };
        if index >= axis_len {
            return Err(PotionMotionBoardError::AxisIndexOutOfBounds {
                axis,
                index,
                axis_len,
            });
        }

        let line_len = if is_column { self.rows } else { self.cols };
        let line_len_i64 = line_len as i64;
        let shift = if allow_wrapping {
            i64::from(displacement) % line_len_i64
        } else {
            i64::from(displacement)
        };
        if shift == 0 {
            return Ok((self.clone(), false));
        }

        let mut next_grid = self.grid.clone();
        let mut changed = false;
        for destination in 0..line_len {
            let mut source = destination as i64 - shift;
            if allow_wrapping {
                source = source.rem_euclid(line_len_i64);
            }
            let (row, col) = if is_column {
                (destination, index)
            } else {
                (index, destination)
            };
            let cell = if source < 0 || source >= line_len_i64 {
                fill.token()
            } else if is_column {
                self.grid[source as usize][index].as_str()
            } else {
                self.grid[index][source as usize].as_str()
            };
            if cell != self.grid[row][col] {
                changed = true;
            }
            next_grid[row][col] = cell.to_string();
        }

        if changed {
            Ok((
                Self {
                    rows: self.rows,
                    cols: self.cols,
                    grid: next_grid,
                },
                true,
            ))
        } else {
            Ok((self.clone(), false))
        }
    }

    /// Generates all scoring single-line moves in the exact stable order of C# `ScoringMoves`:
    /// `column` then `row`, ascending line `index`, ascending signed `displacement`.
    fn scoring_moves(
        &self,
        allow_wrapping: bool,
        max_displacement: Option<i32>,
    ) -> Vec<PotionMotionMove> {
        let mut moves = Vec::new();
        for axis in [PotionMotionMoveAxis::Column, PotionMotionMoveAxis::Row] {
            let is_column = matches!(axis, PotionMotionMoveAxis::Column);
            let axis_count = if is_column { self.cols } else { self.rows };
            let length = if is_column { self.rows } else { self.cols };
            let max_line = (length.saturating_sub(1)) as i32;
            let limit = match max_displacement {
                Some(cap) => max_line.min(cap),
                None => max_line,
            };
            if limit <= 0 {
                continue;
            }

            for index in 0..axis_count {
                for displacement in -limit..=limit {
                    if displacement == 0 {
                        continue;
                    }
                    let Ok((simulated, changed)) = self.apply_slide_inner(
                        index,
                        displacement,
                        allow_wrapping,
                        axis,
                        NonWrappingSlideFill::Empty,
                    ) else {
                        continue;
                    };
                    if !changed {
                        continue;
                    }
                    let matches = simulated.find_matches();
                    if matches.is_empty() {
                        continue;
                    }
                    let matched_cell_count: usize = matches.iter().map(Vec::len).sum();
                    let score = score_groups(&matches);
                    moves.push(PotionMotionMove {
                        move_type: axis,
                        index,
                        displacement,
                        score,
                        matched_cell_count,
                        allow_wrapping,
                    });
                }
            }
        }
        moves
    }
}

fn normalize_cell(raw: &str) -> String {
    raw.trim().to_lowercase()
}

fn is_unknown_token(normalized: &str) -> bool {
    UNKNOWN_CELL_TOKENS.contains(&normalized)
}

fn score_groups(groups: &[Vec<(usize, usize)>]) -> i32 {
    let mut score: i32 = 0;
    for group in groups {
        let len = group.len() as i32;
        score = score.saturating_add(len * 10 + (len - 3) * 5);
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_normalization_and_bounds_fail_closed() {
        let board = PotionMotionBoard::new(&[[" Red ", "BLUE"], ["green", "Yellow"]]).unwrap();
        assert_eq!(board.rows(), 2);
        assert_eq!(board.cols(), 2);
        assert_eq!(board.get_cell(0, 0).unwrap(), "red");
        assert_eq!(board.get_cell(0, 1).unwrap(), "blue");
        assert_eq!(board.get_cell(1, 1).unwrap(), "yellow");
        assert!(matches!(
            board.get_cell(2, 0),
            Err(PotionMotionBoardError::CellOutOfBounds { .. })
        ));

        let empty: &[&[&str]] = &[];
        assert!(matches!(
            PotionMotionBoard::new(empty),
            Err(PotionMotionBoardError::InvalidDimensions { rows: 0, cols: 0 })
        ));

        let ragged = [vec!["red", "blue"], vec!["green"]];
        assert!(matches!(
            PotionMotionBoard::new(&ragged),
            Err(PotionMotionBoardError::RaggedRow {
                row_index: 1,
                expected_cols: 2,
                actual_cols: 1
            })
        ));

        let oversized = vec![vec!["r"; MAX_BOARD_DIMENSION + 1]; 1];
        assert!(matches!(
            PotionMotionBoard::new(&oversized),
            Err(PotionMotionBoardError::InvalidDimensions { .. })
        ));
    }

    #[test]
    fn bent_l_shape_diagonal_and_unknown_tokens_match_python_and_csharp() {
        let l_shape = PotionMotionBoard::new(&[
            ["yellow", "blue", "green"],
            ["yellow", "purple", "red"],
            ["yellow", "yellow", "blue"],
        ])
        .unwrap();
        let groups = l_shape.find_connected_groups(3);
        assert_eq!(groups, vec![vec![(0, 0), (1, 0), (2, 0), (2, 1)]]);
        assert_eq!(l_shape.evaluate_board(3).0, 45);

        let diagonal = PotionMotionBoard::new(&[
            ["red", "blue", "green"],
            ["blue", "red", "yellow"],
            ["green", "yellow", "red"],
        ])
        .unwrap();
        assert!(diagonal.find_matches().is_empty());
        assert_eq!(diagonal.evaluate_board(3).0, 0);

        let unknown = PotionMotionBoard::new(&[
            ["unknown", "empty", "none"],
            ["?", "", "unknown"],
            ["blue", "yellow", "red"],
        ])
        .unwrap();
        assert!(unknown.find_matches().is_empty());
    }

    #[test]
    fn native_candidates_match_csharp_and_python_synthetic_boards() {
        let cases = [
            (
                "??r?/yrgb/br?g",
                false,
                PotionMotionMoveAxis::Column,
                1,
                -1,
                30,
                3,
            ),
            (
                "??gy/rbby/bgy?",
                false,
                PotionMotionMoveAxis::Row,
                2,
                1,
                60,
                6,
            ),
            (
                "bry?/bgr?/rr?b",
                false,
                PotionMotionMoveAxis::Row,
                1,
                -1,
                45,
                4,
            ),
            (
                "bgyr/gbgg/?ry?",
                false,
                PotionMotionMoveAxis::Column,
                1,
                1,
                45,
                4,
            ),
            (
                "??r?/yrgb/br?g",
                true,
                PotionMotionMoveAxis::Column,
                1,
                -1,
                30,
                3,
            ),
            (
                "??gy/rbby/bgy?",
                true,
                PotionMotionMoveAxis::Row,
                2,
                1,
                60,
                6,
            ),
            (
                "bry?/bgr?/rr?b",
                true,
                PotionMotionMoveAxis::Row,
                2,
                1,
                60,
                6,
            ),
            (
                "bgyr/gbgg/?ry?",
                true,
                PotionMotionMoveAxis::Column,
                1,
                1,
                45,
                4,
            ),
        ];

        for (rows, wrap, axis, index, displacement, score, cells) in cases {
            let board = PotionMotionBoard::from_compact_rows(rows).unwrap();
            assert!(board.find_matches().is_empty(), "pre-match on {rows}");
            assert_eq!(
                board.find_best_move(wrap, None, None).unwrap(),
                Some(PotionMotionMove {
                    move_type: axis,
                    index,
                    displacement,
                    score,
                    matched_cell_count: cells,
                    allow_wrapping: wrap,
                }),
                "mismatch on {rows} wrap={wrap}"
            );
        }
    }

    #[test]
    fn visible_match_must_settle_and_displacement_bounds_are_enforced() {
        let uniform = PotionMotionBoard::from_compact_rows("rrr/rrr/rrr").unwrap();
        assert_eq!(uniform.find_matches().len(), 1);
        assert_eq!(uniform.find_best_move(true, None, None).unwrap(), None);

        for wrap in [false, true] {
            let settling = PotionMotionBoard::from_compact_rows("rrr/bgy").unwrap();
            assert_eq!(settling.find_matches().len(), 1);
            assert_ne!(settling, settling.apply_row_slide(1, 1, wrap).unwrap());
            assert_eq!(settling.find_best_move(wrap, None, None).unwrap(), None);
        }

        let board = PotionMotionBoard::from_compact_rows("??gy/rbby/bgy?").unwrap();
        let best = board.find_best_move(true, None, None).unwrap().unwrap();
        assert_eq!(best.displacement, 1);
        assert_eq!(
            board
                .find_best_move(true, Some(1), None)
                .unwrap()
                .unwrap()
                .displacement
                .abs(),
            1
        );
        assert_eq!(
            board.find_best_move(true, Some(i32::MAX), None).unwrap(),
            Some(best)
        );
        assert_eq!(board.find_best_move(true, Some(0), None).unwrap(), None);
        assert!(matches!(
            board.find_best_move(true, Some(-1), None),
            Err(PotionMotionBoardError::NegativeMaxDisplacement {
                max_displacement: -1
            })
        ));
    }

    #[test]
    fn slides_preserve_source_and_other_lines_with_csharp_and_python_fill_semantics() {
        let board = PotionMotionBoard::from_compact_rows("rb/gg/yr").unwrap();
        let csharp_non_wrap = board.apply_column_slide(0, 1, false).unwrap();
        assert_eq!(
            (0..3)
                .map(|r| csharp_non_wrap.get_cell(r, 0).unwrap())
                .collect::<Vec<_>>(),
            vec!["empty", "r", "g"]
        );
        assert_eq!(
            (0..3)
                .map(|r| csharp_non_wrap.get_cell(r, 1).unwrap())
                .collect::<Vec<_>>(),
            vec!["b", "g", "r"]
        );
        assert_eq!(board.get_cell(0, 0).unwrap(), "r");

        let wrapped = board.apply_column_slide(0, 1, true).unwrap();
        assert_eq!(
            (0..3)
                .map(|r| wrapped.get_cell(r, 0).unwrap())
                .collect::<Vec<_>>(),
            vec!["y", "r", "g"]
        );

        let py_non_wrap = board.shift_col(0, 1, false).unwrap();
        assert_eq!(py_non_wrap.get_cell(0, 0).unwrap(), "unknown");
        assert_eq!(py_non_wrap.get_cell(1, 0).unwrap(), "r");
        assert_eq!(py_non_wrap.get_cell(2, 0).unwrap(), "g");
    }

    #[test]
    fn refill_planner_matches_saved_game_regressions_and_exclusions() {
        // Level 13 saved game: preserves a second swipe instead of taking the largest immediate clear.
        let level13 =
            PotionMotionBoard::from_compact_rows("PYPYBPG/KPKORIK/RKGBLKB/CLIOCYL/PBCROGK/GKOIKLO")
                .unwrap();
        assert_eq!(
            level13.find_best_move(true, None, None).unwrap(),
            Some(PotionMotionMove {
                move_type: PotionMotionMoveAxis::Column,
                index: 1,
                displacement: -1,
                score: 60,
                matched_cell_count: 6,
                allow_wrapping: true,
            })
        );
        let safer = PotionMotionMove {
            move_type: PotionMotionMoveAxis::Row,
            index: 1,
            displacement: 2,
            score: 30,
            matched_cell_count: 3,
            allow_wrapping: true,
        };
        assert_eq!(level13.find_refill_move(None), Some(safer.clone()));

        let alias = PotionMotionMove {
            displacement: -5,
            ..safer.clone()
        };
        let mut excluded = BTreeSet::new();
        excluded.insert(safer.clone());
        assert_eq!(
            level13.find_refill_move(Some(&excluded)),
            Some(alias.clone())
        );

        excluded.insert(alias.clone());
        let different = level13.find_refill_move(Some(&excluded)).unwrap();
        assert_ne!(different, safer);
        assert_ne!(different, alias);

        // Level 6 saved game: keeps the original swipe when it already has a continuation.
        let level6 =
            PotionMotionBoard::from_compact_rows("LKKCYKP/LICYPBO/BKOGIPO/RRLLKLI/YGPGKGP/CORPOCG")
                .unwrap();
        let original = PotionMotionMove {
            move_type: PotionMotionMoveAxis::Column,
            index: 2,
            displacement: -2,
            score: 30,
            matched_cell_count: 3,
            allow_wrapping: true,
        };
        assert_eq!(
            level6.find_best_move(true, None, None).unwrap(),
            Some(original.clone())
        );
        assert_eq!(level6.find_refill_move(None), Some(original));

        // Unknown refills never invent moves and a settling board waits.
        let last_observed =
            PotionMotionBoard::from_compact_rows("GRGYBPG/CYLORIK/RLGBLKB/CBIOCYL/PKCROGK/GYOIKLO")
                .unwrap();
        assert_eq!(last_observed.find_refill_move(None), None);
        assert_eq!(
            PotionMotionBoard::from_compact_rows("aaa/bcd")
                .unwrap()
                .find_refill_move(None),
            None
        );
        let single_match = PotionMotionBoard::from_compact_rows("aab/bca").unwrap();
        let expected_single = single_match.find_best_move(true, None, None).unwrap();
        assert!(expected_single.is_some());
        assert_eq!(single_match.find_refill_move(None), expected_single);
    }

    #[test]
    fn replanning_skips_disproven_swipe_and_synthetic_fixture_matches() {
        let board = PotionMotionBoard::from_compact_rows("rgb/bgr/gry").unwrap();
        let original = board.find_best_move(true, None, None).unwrap().unwrap();
        let mut excluded = BTreeSet::new();
        excluded.insert(original.clone());
        let alternate = board
            .find_best_move(true, None, Some(&excluded))
            .unwrap()
            .unwrap();
        assert_ne!(original, alternate);
        assert!(alternate.score <= original.score);

        // Shared fixture: tools/fixtures/potion_motion/synthetic-cases.json
        let raw = include_str!("../../../tools/fixtures/potion_motion/synthetic-cases.json");
        let parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
        let cases = parsed["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 4);
        let (mut grouped, mut wrapped) = (0, 0);
        for case in cases {
            let grid: Vec<Vec<String>> = case["grid"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    r.as_array()
                        .unwrap()
                        .iter()
                        .map(|c| c.as_str().unwrap().to_string())
                        .collect()
                })
                .collect();
            let b = PotionMotionBoard::new(&grid).unwrap();
            if let Some(expected_groups) = case.get("expected_groups").and_then(|v| v.as_array()) {
                let expected: Vec<Vec<(usize, usize)>> = expected_groups
                    .iter()
                    .map(|g| {
                        let mut coords: Vec<(usize, usize)> = g
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|pt| {
                                (
                                    pt[0].as_u64().unwrap() as usize,
                                    pt[1].as_u64().unwrap() as usize,
                                )
                            })
                            .collect();
                        coords.sort_unstable();
                        coords
                    })
                    .collect();
                grouped += 1;
                let (score, groups) = b.evaluate_board(3);
                assert_eq!(groups, expected, "case {}", case["id"]);
                let min_score = case["expected_min_score"].as_i64().unwrap() as i32;
                assert!(score >= min_score, "case {}", case["id"]);
            }
            if case
                .get("requires_wrapping")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let no_wrap = b.find_best_moves(false, 5, None);
                let with_wrap = b.find_best_moves(true, 5, None);
                // Row 0 (["red", "blue", "green", "red"]) only forms a red match with wrapping enabled.
                assert!(!no_wrap
                    .iter()
                    .any(|p| p.move_type == PotionMotionMoveAxis::Row && p.index == 0));
                assert!(with_wrap
                    .iter()
                    .any(|p| p.move_type == PotionMotionMoveAxis::Row
                        && p.index == 0
                        && p.displacement == 1
                        && p.score == 30));
                assert_eq!(no_wrap.len(), 3);
                assert_eq!(no_wrap[0].move_type, PotionMotionMoveAxis::Row);
                assert_eq!(no_wrap[0].index, 1);
                assert_eq!(no_wrap[0].displacement, -2);
                assert_eq!(with_wrap.len(), 5);
                assert_eq!(with_wrap[0].move_type, PotionMotionMoveAxis::Row);
                assert_eq!(with_wrap[0].index, 0);
                assert_eq!(with_wrap[0].displacement, -3);
                wrapped += 1;
            }
        }
        // Without this, a renamed fixture key would skip every assertion above.
        assert_eq!((grouped, wrapped), (3, 1));
    }

    #[test]
    fn proposal_displacement_limits_are_honoured_and_bounded() {
        let board = PotionMotionBoard::from_compact_rows("??gy/rbby/bgy?").unwrap();
        assert!(board.find_best_moves(true, 50, Some(0)).is_empty());
        let all = board.find_best_moves(true, 50, None);
        assert!(!all.is_empty());
        for limit in [3, i32::MAX as usize + 1, usize::MAX] {
            assert_eq!(board.find_best_moves(true, 50, Some(limit)), all, "{limit}");
        }
    }
}
