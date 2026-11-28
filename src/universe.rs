//! The board the app runs on: a finite [`Board`] with edges, or the unbounded
//! [`Plane`]. Cells have signed coordinates here, so the app has one way to
//! address a cell, and a finite board takes only those it has.
use crate::{
    board::{Board, BoundaryMode, PackedCells},
    patterns::{PatternParseError, RleWriter, read_rle_runs},
    plane::{Plane, PlaneSnapshot},
    rule::Rule,
    sparse_board::{
        CellRect, PLANE_CHUNKS_MAX, PLANE_EXPORT_CELLS_MAX, PlaneFull, SparseBoard,
        UnboundedRuleError,
    },
};

#[derive(Debug, Clone)]
pub enum Universe {
    Finite(Board),
    Unbounded(Plane),
}

/// The cells of an earlier state, and what it takes to bring back the kind of
/// board that held them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellSnapshot {
    Finite {
        cells: PackedCells,
        cols: usize,
        rows: usize,
        mode: BoundaryMode,
    },
    Unbounded(PlaneSnapshot),
}

impl CellSnapshot {
    /// Memory this holds, for keeping undo history within its budget.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Finite { cells, .. } => cells.bytes(),
            Self::Unbounded(snapshot) => snapshot.bytes(),
        }
    }

    pub fn is_unbounded(&self) -> bool {
        matches!(self, Self::Unbounded(_))
    }
}

impl Universe {
    /// The board, for what only makes sense with edges or a fixed size.
    pub fn finite(&self) -> Option<&Board> {
        match self {
            Self::Finite(board) => Some(board),
            Self::Unbounded(_) => None,
        }
    }

    pub fn finite_mut(&mut self) -> Option<&mut Board> {
        match self {
            Self::Finite(board) => Some(board),
            Self::Unbounded(_) => None,
        }
    }

    /// Width and height in cells. `None` on the unbounded board.
    pub fn size(&self) -> Option<(usize, usize)> {
        self.finite().map(Board::size)
    }

    /// Whether the board has this cell, dead or alive.
    pub fn contains(&self, x: i64, y: i64) -> bool {
        match self {
            Self::Finite(board) => board_cell(board, x, y).is_some(),
            Self::Unbounded(_) => true,
        }
    }

    pub fn is_alive(&self, x: i64, y: i64) -> bool {
        match self {
            Self::Finite(board) => {
                board_cell(board, x, y).is_some_and(|(col, row)| board.is_alive(col, row))
            }
            Self::Unbounded(plane) => plane.is_alive(x, y),
        }
    }

    pub fn populate(&mut self, x: i64, y: i64) -> bool {
        match self {
            Self::Finite(board) => {
                board_cell(board, x, y).is_some_and(|(col, row)| board.populate(col, row))
            }
            Self::Unbounded(plane) => plane.populate(x, y),
        }
    }

    pub fn depopulate(&mut self, x: i64, y: i64) -> bool {
        match self {
            Self::Finite(board) => {
                board_cell(board, x, y).is_some_and(|(col, row)| board.depopulate(col, row))
            }
            Self::Unbounded(plane) => plane.depopulate(x, y),
        }
    }

    pub fn clear(&mut self) -> bool {
        match self {
            Self::Finite(board) => board.clear(),
            Self::Unbounded(plane) => plane.clear(),
        }
    }

    /// Calls `visit` with each run of live cells in `rect` as `(x, y, length)`,
    /// row by row from the lowest and left to right. A run may come in pieces.
    /// On the plane this reads only the chunks `rect` touches.
    pub fn for_each_live_run_in(&self, rect: CellRect, mut visit: impl FnMut(i64, i64, usize)) {
        match self {
            Self::Finite(board) => {
                // Only the part of `rect` on the board has cells.
                let (cols, rows) = board.size();
                let clip = |start: i64, length: usize, end: usize| {
                    let clamp = |at: i64| at.clamp(0, end as i64) as usize;
                    let first = clamp(start);
                    (
                        first,
                        clamp(start.saturating_add_unsigned(length as u64)) - first,
                    )
                };
                let (left, width) = clip(rect.left, rect.width, cols);
                let (bottom, height) = clip(rect.bottom, rect.height, rows);
                board.for_each_live_run_in((left, bottom), (width, height), |x, y, length| {
                    visit(x as i64, y as i64, length);
                });
            }
            Self::Unbounded(plane) => plane.for_each_live_run_in(rect, visit),
        }
    }

    /// Kills every live cell in `rect`, and returns how many there were.
    pub fn clear_rect(&mut self, rect: CellRect) -> usize {
        match self {
            Self::Finite(_) => {
                let mut killed = 0;
                for y in rect.bottom..rect.bottom + rect.height as i64 {
                    for x in rect.left..rect.left + rect.width as i64 {
                        killed += usize::from(self.depopulate(x, y));
                    }
                }
                killed
            }
            Self::Unbounded(plane) => plane.clear_rect(rect),
        }
    }

    /// Steps unless an unbounded board would end up with more than `max_chunks`
    /// chunks, in which case it is left as it was.
    pub fn step_within(&mut self, max_chunks: usize) -> Result<bool, PlaneFull> {
        match self {
            Self::Finite(board) => Ok(board.step()),
            Self::Unbounded(plane) => plane.step_within(max_chunks),
        }
    }

    pub fn rule(&self) -> Rule {
        match self {
            Self::Finite(board) => board.rule(),
            Self::Unbounded(plane) => plane.rule(),
        }
    }

    pub fn allows_rule(&self, rule: Rule) -> bool {
        match self {
            Self::Finite(_) => true,
            Self::Unbounded(_) => !rule.births_from_nothing(),
        }
    }

    /// Whether a move onto the plane would be accepted, the rule being all that
    /// can stand in its way.
    pub fn allows_unbounded(&self) -> bool {
        !self.rule().births_from_nothing()
    }

    /// Returns whether the rule actually changed, which it won't if refused by
    /// [`allows_rule`](Self::allows_rule).
    pub fn set_rule(&mut self, rule: Rule) -> bool {
        match self {
            Self::Finite(board) => board.set_rule(rule),
            Self::Unbounded(plane) => plane.set_rule(rule).unwrap_or(false),
        }
    }

    /// `None` on the unbounded board, which has no edges.
    pub fn boundary_mode(&self) -> Option<BoundaryMode> {
        self.finite().map(Board::boundary_mode)
    }

    /// Changes the edges of a finite board. Giving the unbounded board edges has
    /// to pick a size, which is [`App::set_boundary_mode`]'s to do.
    ///
    /// [`App::set_boundary_mode`]: crate::app::App::set_boundary_mode
    pub fn set_boundary_mode(&mut self, mode: BoundaryMode) {
        if let Self::Finite(board) = self {
            board.set_boundary_mode(mode);
        }
    }

    pub fn boundary_mode_label(&self) -> &'static str {
        match self {
            Self::Finite(board) => board.boundary_mode_label(),
            Self::Unbounded(_) => "Unbounded",
        }
    }

    pub fn live_cells_count(&self) -> usize {
        match self {
            Self::Finite(board) => board.live_cells_count(),
            Self::Unbounded(plane) => plane.live_cells_count(),
        }
    }

    /// Identifies the current generation among others of the same run.
    pub fn fingerprint(&self) -> u64 {
        match self {
            Self::Finite(board) => board.fingerprint(),
            Self::Unbounded(plane) => plane.fingerprint(),
        }
    }

    pub fn snapshot_cells(&self) -> CellSnapshot {
        match self {
            Self::Finite(board) => {
                let (cols, rows) = board.size();
                CellSnapshot::Finite {
                    cells: board.snapshot_cells(),
                    cols,
                    rows,
                    mode: board.boundary_mode(),
                }
            }
            Self::Unbounded(plane) => CellSnapshot::Unbounded(plane.snapshot()),
        }
    }

    /// Brings back the cells of `snapshot`, and the kind of board that held them
    /// if this is the other kind. A finite board keeps its size: a snapshot taken
    /// before a resize brings back the cells that fit, as the resize itself
    /// would. The rule is the caller's to restore.
    pub fn restore_cells(&mut self, snapshot: CellSnapshot) {
        match (&mut *self, snapshot) {
            (
                Self::Finite(board),
                CellSnapshot::Finite {
                    cells, cols, rows, ..
                },
            ) => {
                let (to_cols, to_rows) = board.size();
                if (cols, rows) == (to_cols, to_rows) {
                    board.restore_snapshot(&cells);
                } else {
                    let mut resized = Board::new(cols, rows);
                    resized.restore_snapshot(&cells);
                    resized.resize(to_cols, to_rows);
                    board.restore_snapshot(&resized.snapshot_cells());
                }
            }
            (Self::Unbounded(plane), CellSnapshot::Unbounded(cells)) => plane.restore(cells),
            (
                Self::Unbounded(_),
                CellSnapshot::Finite {
                    cells,
                    cols,
                    rows,
                    mode,
                },
            ) => {
                let mut board = Board::new(cols, rows);
                board.set_boundary_mode(mode);
                board.restore_snapshot(&cells);
                *self = Self::Finite(board);
            }
            (Self::Finite(_), CellSnapshot::Unbounded(cells)) => {
                let mut plane = Plane::default();
                plane.restore(cells);
                *self = Self::Unbounded(plane);
            }
        }
    }

    /// The first cell of a `width` × `height` stamp centred on `(x, y)`. A finite
    /// board holds it back from its low edges; the plane has none.
    pub fn stamp_origin(&self, (x, y): (i64, i64), (width, height): (usize, usize)) -> (i64, i64) {
        let origin = (x - width as i64 / 2, y - height as i64 / 2);
        match self {
            Self::Finite(_) => (origin.0.max(0), origin.1.max(0)),
            Self::Unbounded(_) => origin,
        }
    }
}

fn board_cell(board: &Board, x: i64, y: i64) -> Option<(usize, usize)> {
    let (cols, rows) = board.size();
    let (col, row) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    (col < cols && row < rows).then_some((col, row))
}

/// A board's cells and rule on the plane, with the board's centre at the origin,
/// where a canvas centred on the board stays centred on the plane.
pub fn plane_from_board(board: &Board) -> Result<Plane, UnboundedRuleError> {
    let mut plane = SparseBoard::default();
    plane.set_rule(board.rule())?;
    let (cols, rows) = board.size();
    let origin = (-((cols / 2) as i64), -((rows / 2) as i64));
    for run in board.row_cells() {
        let (x, y) = ((run.first % cols) as i64, (run.first / cols) as i64);
        let mut cells = run.alive;
        while cells != 0 {
            let start = cells.trailing_zeros();
            let length = (cells >> start).trailing_ones();
            plane.populate_run(
                origin.0 + x + i64::from(start),
                origin.1 + y,
                length as usize,
            );
            cells &= u64::MAX.checked_shl(start + length).unwrap_or(0);
        }
    }
    Ok(plane.into())
}

/// The part of the plane a `cols` × `rows` board centred on the origin can hold.
pub fn board_from_plane(plane: &Plane, cols: usize, rows: usize, mode: BoundaryMode) -> Board {
    let mut board = Board::new(cols, rows);
    board.set_rule(plane.rule());
    board.set_boundary_mode(mode);
    // Cells past the board's edges are left out.
    let (left, bottom) = (-((cols / 2) as i64), -((rows / 2) as i64));
    let area = CellRect {
        left,
        bottom,
        width: cols,
        height: rows,
    };
    let mut cells = Vec::new();
    plane.for_each_live_run_in(area, |x, y, length| {
        let (col, row) = ((x - left) as usize, (y - bottom) as usize);
        cells.extend((col..col + length).map(|col| (col, row)));
    });
    board.replace_cells(cells);
    board
}

/// How far from the origin a file may put cells. Far past anywhere a run can
/// get to, and short of where arithmetic on coordinates could overflow.
const PLANE_REACH: i64 = 1 << 61;

fn within_reach(start: i64, span: usize) -> bool {
    let reach = -PLANE_REACH..=PLANE_REACH;
    span <= PLANE_REACH as usize && reach.contains(&start) && reach.contains(&(start + span as i64))
}

/// A plane's live cells as RLE, cropped to their bounding box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaneRle {
    pub rle: String,
    /// The lowest corner of the box, which is where the RLE starts.
    pub origin: (i64, i64),
    pub width: usize,
    pub height: usize,
}

/// `None` for a plane with no live cells. Walks runs of chunks rather than
/// laying out the bounding box, which needn't fit in memory.
pub fn plane_to_rle(plane: &Plane, comment: &str) -> Option<PlaneRle> {
    let (min, max) = plane.live_bounds()?;
    let mut writer = RleWriter::default();
    plane.for_each_live_run(|x, y, length| {
        writer.cells((x - min.0) as usize, (y - min.1) as usize, length);
    });
    let (width, height) = ((max.0 - min.0 + 1) as usize, (max.1 - min.1 + 1) as usize);
    Some(PlaneRle {
        rle: writer.finish(width, height, Some(plane.rule()), comment),
        origin: min,
        width,
        height,
    })
}

/// The cells of `source` with its first at `origin`, and the rule of its header,
/// which is the caller's to apply. Runs are checked before they are expanded, so
/// a short file can't ask for more than the plane may hold.
pub fn plane_from_rle(
    source: &str,
    origin: (i64, i64),
) -> Result<(Plane, Option<Rule>), PatternParseError> {
    // A run stops only once past the budget, and what it saved has to reopen.
    let (plane, rule) = plane_within(source, origin, PLANE_EXPORT_CELLS_MAX, 2 * PLANE_CHUNKS_MAX)?;
    Ok((plane.into(), rule))
}

fn plane_within(
    source: &str,
    origin: (i64, i64),
    cells_max: usize,
    chunks_max: usize,
) -> Result<(SparseBoard, Option<Rule>), PatternParseError> {
    let mut plane = SparseBoard::default();
    let mut cells = 0usize;
    let (_, _, rule) = read_rle_runs(source, |x, y, length| {
        cells = cells.saturating_add(length);
        if cells > cells_max {
            return Err(PatternParseError::PlaneTooLarge);
        }
        if !within_reach(origin.0, x + length) || !within_reach(origin.1, y + 1) {
            return Err(PatternParseError::PlaneOutOfReach);
        }
        let (x, y) = (origin.0 + x as i64, origin.1 + y as i64);
        // Counted before it is written, as one run can cross many chunks.
        if plane.chunk_count() + plane.chunks_added_by_run(x, y, length) > chunks_max {
            return Err(PatternParseError::PlaneTooLarge);
        }
        plane.populate_run(x, y, length);
        Ok(())
    })?;
    Ok((plane, rule))
}

#[cfg(test)]
mod tests {
    use super::{
        PLANE_REACH, Universe, board_from_plane, plane_from_board, plane_from_rle, plane_to_rle,
        plane_within,
    };
    use crate::{
        board::{Board, BoundaryMode},
        patterns::PatternParseError,
        plane::Plane,
        rule::Rule,
        sparse_board::UnboundedRuleError,
    };

    fn sorted(plane: &Plane) -> Vec<(i64, i64)> {
        let mut cells = Vec::new();
        plane.for_each_live_run(|x, y, len| cells.extend((0..len as i64).map(|dx| (x + dx, y))));
        cells.sort_unstable();
        cells
    }

    #[test]
    fn rle_brings_the_plane_back_where_it_was() {
        let mut plane = Plane::default();
        plane.set_rule(Rule::parse("B36/S23").unwrap()).unwrap();
        let far = 1i64 << 40;
        for cell in [
            (-far, far),
            (-far + 1, far),
            (-far + 63, far),
            (-far + 64, far),
            (-far + 900, far + 100),
            (-far - 5, far + 3),
        ] {
            plane.populate(cell.0, cell.1);
        }
        let export = plane_to_rle(&plane, "").unwrap();
        assert_eq!(export.origin, (-far - 5, far));
        assert_eq!((export.width, export.height), (906, 101));

        let (restored, rule) = plane_from_rle(&export.rle, export.origin).unwrap();
        assert_eq!(rule, Some(plane.rule()));
        assert_eq!(sorted(&restored), sorted(&plane));
        assert_eq!(restored.live_cells_count(), plane.live_cells_count());
    }

    #[test]
    fn an_empty_plane_has_no_rle() {
        assert_eq!(plane_to_rle(&Plane::default(), ""), None);
    }

    #[test]
    fn rle_stops_at_the_limits_of_the_plane_before_expanding_a_run() {
        fn too_long<T>(result: Result<T, PatternParseError>) -> bool {
            matches!(result, Err(PatternParseError::PlaneTooLarge))
        }
        let run = "x = 90000000000, y = 1\n90000000000o!";
        assert!(too_long(plane_from_rle(run, (0, 0))));

        // Up to the limit of live cells, and one past it.
        let three = "x = 3, y = 1\n3o!";
        assert!(plane_within(three, (0, 0), 3, 8).is_ok());
        assert!(too_long(plane_within(three, (0, 0), 2, 8)));

        // Three chunks, of which the last would be one too many.
        let spread = "x = 201, y = 1\no99bo99bo!";
        assert!(plane_within(spread, (0, 0), 8, 3).is_ok());
        assert!(too_long(plane_within(spread, (0, 0), 8, 2)));

        // One run across three chunks is counted before any of it is written.
        let wide = "x = 129, y = 1\n129o!";
        assert!(plane_within(wide, (0, 0), 200, 3).is_ok());
        assert!(too_long(plane_within(wide, (0, 0), 200, 2)));
    }

    #[test]
    fn rle_stays_within_reach_of_the_origin() {
        let glider = "x = 2, y = 2\n2o$bo!";
        let at = |x, y| plane_from_rle(glider, (x, y)).map(|_| ());
        let out = Err(PatternParseError::PlaneOutOfReach);
        assert_eq!(at(PLANE_REACH - 2, 0), Ok(()));
        assert_eq!(at(PLANE_REACH - 1, 0), out);
        assert_eq!(at(0, PLANE_REACH - 2), Ok(()));
        assert_eq!(at(0, PLANE_REACH - 1), out);
        assert_eq!(at(-PLANE_REACH, -PLANE_REACH), Ok(()));
        assert_eq!(at(-PLANE_REACH - 1, 0), out);
        assert_eq!(at(0, i64::MIN), out);
        assert_eq!(at(i64::MAX, 0), out);
    }

    fn finite() -> Universe {
        Universe::Finite(Board::new(16, 8))
    }

    fn unbounded() -> Universe {
        Universe::Unbounded(Plane::default())
    }

    #[test]
    fn a_finite_board_turns_away_cells_it_does_not_have() {
        let mut board = finite();
        for (x, y) in [(-1, 0), (0, -1), (16, 0), (0, 8), (i64::MAX, i64::MIN)] {
            assert!(!board.contains(x, y));
            assert!(!board.populate(x, y));
            assert!(!board.is_alive(x, y));
            assert!(!board.depopulate(x, y));
        }
        assert!(board.contains(15, 7));
        assert!(board.populate(15, 7));
        assert!(board.is_alive(15, 7));
        assert_eq!(board.live_cells_count(), 1);
    }

    #[test]
    fn the_unbounded_board_has_every_cell() {
        let mut board = unbounded();
        assert!(board.contains(-1, -1));
        assert!(board.contains(1 << 40, -(1 << 40)));
        assert!(board.populate(-1, 1 << 40));
        assert!(board.is_alive(-1, 1 << 40));
        assert!(board.depopulate(-1, 1 << 40));
        assert_eq!(board.size(), None);
        assert_eq!(board.boundary_mode(), None);
    }

    #[test]
    fn only_the_unbounded_board_refuses_b0() {
        let b0 = Rule::parse("B03/S23").unwrap();
        let mut board = finite();
        assert!(board.allows_rule(b0));
        assert!(board.set_rule(b0));

        let mut board = unbounded();
        let rule = board.rule();
        assert!(!board.allows_rule(b0));
        assert!(!board.set_rule(b0));
        assert_eq!(board.rule(), rule);
    }

    #[test]
    fn snapshots_restore_both_kinds_of_board() {
        for mut board in [finite(), unbounded()] {
            board.populate(3, 3);
            let snapshot = board.snapshot_cells();
            board.populate(4, 4);
            assert_ne!(board.snapshot_cells(), snapshot);
            board.restore_cells(snapshot.clone());
            assert_eq!(board.snapshot_cells(), snapshot);
            assert!(!board.is_alive(4, 4));
        }
    }

    #[test]
    fn a_snapshot_brings_back_the_kind_of_board_that_took_it() {
        let mut board = Board::new(16, 8);
        board.set_boundary_mode(BoundaryMode::Fixed);
        board.populate(3, 4);
        let finite = Universe::Finite(board);
        let finite_cells = finite.snapshot_cells();
        assert!(!finite_cells.is_unbounded());

        let mut restored = unbounded();
        restored.populate(-40, -40);
        let plane_cells = restored.snapshot_cells();
        assert!(plane_cells.is_unbounded());

        restored.restore_cells(finite_cells.clone());
        assert_eq!(restored.size(), Some((16, 8)));
        assert_eq!(restored.boundary_mode(), Some(BoundaryMode::Fixed));
        assert!(restored.is_alive(3, 4));
        assert_eq!(restored.snapshot_cells(), finite_cells);

        restored.restore_cells(plane_cells.clone());
        assert_eq!(restored.size(), None);
        assert!(restored.is_alive(-40, -40));
        assert_eq!(restored.snapshot_cells(), plane_cells);
    }

    #[test]
    fn snapshots_measure_the_memory_they_hold() {
        let mut board = unbounded();
        assert_eq!(board.snapshot_cells().bytes(), 0);
        // Two chunks, whose cells take 512 bytes each.
        board.populate(0, 0);
        board.populate(-1, 0);
        assert_eq!(board.snapshot_cells().bytes(), 1024);
        // One chunk holds the whole of a 16 × 8 board, at the same 512 bytes.
        assert_eq!(finite().snapshot_cells().bytes(), 512);
    }

    #[test]
    fn stamps_start_past_a_finite_edge_only_on_the_plane() {
        assert_eq!(finite().stamp_origin((1, 2), (6, 6)), (0, 0));
        assert_eq!(finite().stamp_origin((10, 5), (6, 4)), (7, 3));
        assert_eq!(unbounded().stamp_origin((1, 2), (6, 6)), (-2, -1));
    }

    #[test]
    fn the_board_centre_becomes_the_origin_and_back() {
        let mut board = Board::new(16, 8);
        let rule = Rule::parse("B36/S23").unwrap();
        board.set_rule(rule);
        for (col, row) in [(8, 4), (0, 0), (15, 7)] {
            board.populate(col, row);
        }

        let plane = plane_from_board(&board).unwrap();
        assert_eq!(plane.rule(), rule);
        assert_eq!(plane.live_cells_count(), 3);
        assert!(plane.is_alive(0, 0));
        assert!(plane.is_alive(-8, -4));
        assert!(plane.is_alive(7, 3));

        let back = board_from_plane(&plane, 16, 8, BoundaryMode::Fixed);
        assert_eq!(back.snapshot_cells(), board.snapshot_cells());
        assert_eq!(back.rule(), rule);
        assert_eq!(back.boundary_mode(), BoundaryMode::Fixed);
    }

    #[test]
    fn a_b0_board_cannot_move_onto_the_plane() {
        let mut board = Board::new(8, 8);
        board.set_rule(Rule::parse("B0/S").unwrap());
        assert_eq!(plane_from_board(&board).err(), Some(UnboundedRuleError));
    }

    #[test]
    fn a_board_keeps_only_the_cells_that_fit() {
        let mut plane = Plane::default();
        for (x, y) in [
            (0, 0),
            (-4, -4),
            (3, 3),
            (4, 0),
            (0, 4),
            (-5, 0),
            (i64::MAX, 0),
            (0, i64::MAX),
        ] {
            plane.populate(x, y);
        }
        let board = board_from_plane(&plane, 8, 8, BoundaryMode::Wrap);
        assert_eq!(board.live_cells_count(), 3);
        assert!(board.is_alive(4, 4));
        assert!(board.is_alive(0, 0));
        assert!(board.is_alive(7, 7));
    }
}
