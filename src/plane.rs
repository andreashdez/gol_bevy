//! The unbounded board in whichever form holds it: chunks, which step a
//! generation at a time fastest and keep what changed for the view and for cell
//! age, or, natively, a HashLife tree, which steps any number of generations
//! and holds patterns chunks can't. Everything outside asks the plane, not its
//! form.

#[cfg(not(target_arch = "wasm32"))]
use crate::hashlife::{StepControl, Stopped, TREE_NODES_MAX, TreeBoard};
use crate::{
    rule::Rule,
    sparse_board::{
        BlockGrid, CellRect, DirtyChunks, PlaneFull, SparseBoard, SparseSnapshot,
        UnboundedRuleError,
    },
};

#[derive(Debug, Clone)]
pub enum Plane {
    Chunks(SparseBoard),
    #[cfg(not(target_arch = "wasm32"))]
    Tree(TreePlane),
}

/// A tree, and whether the view has seen it since it last changed. A tree keeps
/// no record of which cells changed, so the view paints all of it again.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct TreePlane {
    tree: TreeBoard,
    repaint: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl TreePlane {
    fn changed(&mut self, changed: bool) -> bool {
        self.repaint |= changed;
        changed
    }
}

impl Default for Plane {
    fn default() -> Self {
        Self::Chunks(SparseBoard::default())
    }
}

/// The cells of an earlier plane, in the form it had.
#[derive(Debug, Clone)]
pub enum PlaneSnapshot {
    Chunks(SparseSnapshot),
    #[cfg(not(target_arch = "wasm32"))]
    Tree(TreeBoard),
}

impl PartialEq for PlaneSnapshot {
    /// Snapshots of different forms differ, whatever their cells. Trees compare
    /// by fingerprint, which equal cells share.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Chunks(a), Self::Chunks(b)) => a == b,
            #[cfg(not(target_arch = "wasm32"))]
            (Self::Tree(a), Self::Tree(b)) => {
                a.rule() == b.rule() && a.fingerprint() == b.fingerprint()
            }
            #[cfg(not(target_arch = "wasm32"))]
            _ => false,
        }
    }
}

impl Eq for PlaneSnapshot {}

impl PlaneSnapshot {
    /// Memory the snapshot could be holding on its own, once the board has moved on.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Chunks(snapshot) => snapshot.bytes(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(tree) => tree.bytes(),
        }
    }
}

impl From<SparseBoard> for Plane {
    fn from(board: SparseBoard) -> Self {
        Self::Chunks(board)
    }
}

impl Plane {
    /// The chunks, if the plane is held as chunks, for what only they keep:
    /// which cells changed, and so how long ago each did.
    pub fn chunks(&self) -> Option<&SparseBoard> {
        match self {
            Self::Chunks(board) => Some(board),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(_) => None,
        }
    }

    /// The form and its size, for the diagnostics: chunks, or a tree's nodes,
    /// which are cheaper to count than the chunks it would take.
    pub fn form_label(&self) -> String {
        match self {
            Self::Chunks(board) => format!("{} chunks", board.chunk_count()),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => format!("HashLife, {} nodes", plane.tree.node_count()),
        }
    }

    /// The same cells and rule as a tree.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn into_tree(self) -> Self {
        match self {
            Self::Chunks(board) => Self::Tree(TreePlane {
                tree: TreeBoard::from_sparse(&board),
                repaint: true,
            }),
            tree @ Self::Tree(_) => tree,
        }
    }

    /// The same cells and rule as chunks, however many it takes.
    pub fn into_chunks(self) -> Self {
        match self {
            chunks @ Self::Chunks(_) => chunks,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => Self::Chunks(plane.tree.to_sparse()),
        }
    }

    /// The cells and rule as a tree to step, from chunks if need be, unless
    /// `control` gives up or the cells need more nodes than it allows. Natively
    /// only, and best off the main thread for a large plane.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn into_tree_board(self, control: &StepControl) -> Result<TreeBoard, Stopped> {
        match self {
            Self::Chunks(board) => TreeBoard::from_sparse_within(&board, control),
            Self::Tree(plane) => Ok(plane.tree),
        }
    }

    /// A stepped tree back on the plane: as chunks if they would take at most
    /// half of `chunk_budget`, leaving room to run on, otherwise as the tree.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_tree(tree: TreeBoard, chunk_budget: usize) -> Self {
        if tree.chunk_count() <= chunk_budget / 2 {
            Self::Chunks(tree.to_sparse())
        } else {
            Self::Tree(TreePlane {
                tree,
                repaint: true,
            })
        }
    }

    pub fn rule(&self) -> Rule {
        match self {
            Self::Chunks(board) => board.rule(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.rule(),
        }
    }

    /// Returns whether the rule changed. Refuses rules with B0.
    pub fn set_rule(&mut self, rule: Rule) -> Result<bool, UnboundedRuleError> {
        match self {
            Self::Chunks(board) => board.set_rule(rule),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.set_rule(rule),
        }
    }

    pub fn is_alive(&self, x: i64, y: i64) -> bool {
        match self {
            Self::Chunks(board) => board.is_alive(x, y),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.is_alive(x, y),
        }
    }

    pub fn populate(&mut self, x: i64, y: i64) -> bool {
        match self {
            Self::Chunks(board) => board.populate(x, y),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                let changed = plane.tree.set(x, y, true);
                plane.changed(changed)
            }
        }
    }

    pub fn depopulate(&mut self, x: i64, y: i64) -> bool {
        match self {
            Self::Chunks(board) => board.depopulate(x, y),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                let changed = plane.tree.set(x, y, false);
                plane.changed(changed)
            }
        }
    }

    pub fn clear(&mut self) -> bool {
        match self {
            Self::Chunks(board) => board.clear(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                let changed = plane.tree.clear();
                plane.changed(changed)
            }
        }
    }

    /// Replaces every cell of `rect`, asking `alive` about each in turn, row by
    /// row from the lowest and left to right.
    pub fn replace_rect(&mut self, rect: CellRect, alive: impl FnMut() -> bool) {
        match self {
            Self::Chunks(board) => board.replace_rect(rect, alive),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                plane.tree.replace_rect(rect, alive);
                plane.changed(true);
            }
        }
    }

    /// Kills every live cell in `rect`, and returns how many there were.
    pub fn clear_rect(&mut self, rect: CellRect) -> usize {
        match self {
            Self::Chunks(board) => board.clear_rect(rect),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                let killed = plane.tree.clear_rect(rect);
                plane.changed(killed > 0);
                killed
            }
        }
    }

    /// Runs a generation unless chunks would end up more than `max_chunks`, or
    /// a tree's table more than its budget even once compacted, or its cells
    /// out of reach: then nothing changes. Returns whether any cell changed.
    pub fn step_within(&mut self, max_chunks: usize) -> Result<bool, PlaneFull> {
        match self {
            Self::Chunks(board) => board.step_within(max_chunks),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                let before = plane.tree.fingerprint();
                let control = StepControl::new(TREE_NODES_MAX);
                plane
                    .tree
                    .advance_within(1, &control)
                    .map_err(|_| PlaneFull)?;
                let changed = plane.tree.fingerprint() != before;
                Ok(plane.changed(changed))
            }
        }
    }

    pub fn live_cells_count(&self) -> usize {
        match self {
            Self::Chunks(board) => board.live_cells_count(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => usize::try_from(plane.tree.population()).unwrap_or(usize::MAX),
        }
    }

    /// Inclusive bounds of the live cells.
    pub fn live_bounds(&self) -> Option<((i64, i64), (i64, i64))> {
        match self {
            Self::Chunks(board) => board.live_bounds(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.live_bounds(),
        }
    }

    /// Calls `visit` with the column and row of each block of the grid holding a
    /// live cell, perhaps more than once.
    pub fn for_each_live_block(&self, grid: BlockGrid, visit: impl FnMut(usize, usize)) {
        match self {
            Self::Chunks(board) => board.for_each_live_block(grid, visit),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.for_each_live_block(grid, visit),
        }
    }

    /// Calls `visit` with each run of live cells as `(x, y, length)`, row by row
    /// from the lowest and left to right. A run may come in pieces.
    pub fn for_each_live_run(&self, visit: impl FnMut(i64, i64, usize)) {
        match self {
            Self::Chunks(board) => board.for_each_live_run(visit),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.for_each_live_run(visit),
        }
    }

    /// The same for the runs inside `rect`, cut off at its sides.
    pub fn for_each_live_run_in(&self, rect: CellRect, visit: impl FnMut(i64, i64, usize)) {
        match self {
            Self::Chunks(board) => board.for_each_live_run_in(rect, visit),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.for_each_live_run_in(rect, visit),
        }
    }

    /// Chunks the cells take, or would take as chunks.
    pub fn chunk_count(&self) -> usize {
        match self {
            Self::Chunks(board) => board.chunk_count(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.chunk_count(),
        }
    }

    /// Identifies the current generation among others of the same run. The two
    /// forms work it out differently, so only compare it within one.
    pub fn fingerprint(&self) -> u64 {
        match self {
            Self::Chunks(board) => board.fingerprint(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => plane.tree.fingerprint(),
        }
    }

    pub fn snapshot(&self) -> PlaneSnapshot {
        match self {
            Self::Chunks(board) => PlaneSnapshot::Chunks(board.snapshot()),
            // In a table of its own, so it holds on to its cells and no more.
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => PlaneSnapshot::Tree(plane.tree.compacted()),
        }
    }

    /// Brings back the cells of `snapshot`, in its form. The rule is the
    /// caller's to restore.
    pub fn restore(&mut self, snapshot: PlaneSnapshot) {
        match (&mut *self, snapshot) {
            (Self::Chunks(board), PlaneSnapshot::Chunks(chunks)) => board.restore(chunks),
            #[cfg(not(target_arch = "wasm32"))]
            (_, PlaneSnapshot::Chunks(chunks)) => {
                let mut board = SparseBoard::default();
                board.restore(chunks);
                *self = Self::Chunks(board);
            }
            #[cfg(not(target_arch = "wasm32"))]
            (_, PlaneSnapshot::Tree(tree)) => {
                *self = Self::Tree(TreePlane {
                    tree,
                    repaint: true,
                });
            }
        }
    }

    /// What changed since the view last asked.
    pub fn take_dirty_chunks(&mut self) -> DirtyChunks {
        match self {
            Self::Chunks(board) => board.take_dirty_chunks(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Tree(plane) => {
                if std::mem::take(&mut plane.repaint) {
                    DirtyChunks::Full
                } else {
                    DirtyChunks::None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted_runs(plane: &Plane, rect: Option<CellRect>) -> Vec<(i64, i64)> {
        let mut cells = Vec::new();
        let mut add = |x, y, len: usize| cells.extend((0..len as i64).map(|dx| (x + dx, y)));
        match rect {
            Some(rect) => plane.for_each_live_run_in(rect, &mut add),
            None => plane.for_each_live_run(&mut add),
        }
        cells.sort_unstable();
        cells
    }

    /// The same cells as chunks and as a tree, for checking that the plane
    /// answers alike in either form.
    fn both(cells: &[(i64, i64)]) -> [Plane; 2] {
        let mut chunks = Plane::default();
        for &(x, y) in cells {
            chunks.populate(x, y);
        }
        let tree = chunks.clone().into_tree();
        [chunks, tree]
    }

    #[test]
    fn either_form_answers_alike() {
        let mut rng = fastrand::Rng::with_seed(21);
        let cells: Vec<_> = (0..800)
            .map(|_| (rng.i64(-90..90), rng.i64(-60..120)))
            .collect();
        let [chunks, tree] = both(&cells);
        assert!(chunks.chunks().is_some() && tree.chunks().is_none());
        assert_eq!(tree.live_cells_count(), chunks.live_cells_count());
        assert_eq!(tree.live_bounds(), chunks.live_bounds());
        assert_eq!(tree.chunk_count(), chunks.chunk_count());
        assert_eq!(tree.rule(), chunks.rule());
        assert_eq!(sorted_runs(&tree, None), sorted_runs(&chunks, None));
        let rect = CellRect {
            left: -20,
            bottom: 5,
            width: 77,
            height: 41,
        };
        assert_eq!(
            sorted_runs(&tree, Some(rect)),
            sorted_runs(&chunks, Some(rect))
        );
        let grid = BlockGrid::covering(chunks.live_bounds().unwrap(), 32);
        let blocks = |plane: &Plane| {
            let mut blocks = Vec::new();
            plane.for_each_live_block(grid, |col, row| blocks.push((col, row)));
            blocks.sort_unstable();
            blocks.dedup();
            blocks
        };
        assert_eq!(blocks(&tree), blocks(&chunks));
        for &(x, y) in &cells[..50] {
            assert!(tree.is_alive(x, y) && chunks.is_alive(x, y));
        }
    }

    #[test]
    fn either_form_edits_and_steps_alike() {
        let glider = [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)];
        for mut plane in both(&glider) {
            assert!(plane.populate(40, 40));
            assert!(!plane.populate(40, 40));
            assert!(plane.depopulate(40, 40));
            for _ in 0..8 {
                assert_eq!(plane.step_within(usize::MAX), Ok(true));
            }
            // Rows count upwards, so the glider has moved two cells north-east.
            assert_eq!(
                sorted_runs(&plane, None),
                sorted_runs(&both(&glider.map(|(x, y)| (x + 2, y + 2)))[0], None)
            );
            let mut draws = fastrand::Rng::with_seed(4);
            plane.replace_rect(
                CellRect {
                    left: -10,
                    bottom: -10,
                    width: 9,
                    height: 9,
                },
                || draws.bool(),
            );
            let before = plane.live_cells_count();
            let killed = plane.clear_rect(CellRect {
                left: -10,
                bottom: -10,
                width: 9,
                height: 9,
            });
            assert_eq!(plane.live_cells_count(), before - killed);
            assert!(plane.clear());
            assert_eq!(plane.live_cells_count(), 0);
            assert_eq!(plane.step_within(usize::MAX), Ok(false));
        }
    }

    #[test]
    fn a_snapshot_brings_back_its_cells_in_its_form() {
        let [mut chunks, mut tree] = both(&[(0, 0), (1, 0), (2, 0)]);
        let (chunk_snapshot, tree_snapshot) = (chunks.snapshot(), tree.snapshot());
        assert_ne!(chunk_snapshot, tree_snapshot);
        assert_eq!(tree.snapshot(), tree_snapshot);
        chunks.clear();
        tree.clear();
        chunks.restore(tree_snapshot.clone());
        tree.restore(chunk_snapshot.clone());
        assert!(chunks.chunks().is_none() && tree.chunks().is_some());
        assert_eq!(sorted_runs(&chunks, None), vec![(0, 0), (1, 0), (2, 0)]);
        assert_eq!(sorted_runs(&tree, None), vec![(0, 0), (1, 0), (2, 0)]);
        assert!(tree_snapshot.bytes() > 0 && chunk_snapshot.bytes() > 0);
    }

    #[test]
    fn a_tree_asks_the_view_to_repaint_only_after_a_change() {
        let [_, mut tree] = both(&[(0, 0), (1, 0), (2, 0)]);
        assert_eq!(tree.take_dirty_chunks(), DirtyChunks::Full);
        assert_eq!(tree.take_dirty_chunks(), DirtyChunks::None);
        assert!(!tree.populate(1, 0));
        assert_eq!(tree.take_dirty_chunks(), DirtyChunks::None);
        // A blinker changes every generation.
        tree.step_within(usize::MAX).unwrap();
        assert_eq!(tree.take_dirty_chunks(), DirtyChunks::Full);
        assert_eq!(tree.clone().into_chunks().live_cells_count(), 3);
    }
}
