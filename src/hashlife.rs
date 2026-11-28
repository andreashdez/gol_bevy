//! HashLife: the unbounded plane as a quadtree in which identical squares are
//! stored once, and each square remembers what its middle becomes. A pattern
//! that repeats in space or time then costs memory and time for what is new in
//! it rather than for every cell, so regular patterns run far past what the
//! chunk plane holds, and a step can cover any power of two generations.
//!
//! Squares are nodes of a level: a node of level `L` is `2^L` cells across. A
//! leaf is level 3, 8 × 8 cells in a `u64` with row `y` in byte `y` and cell `x`
//! in bit `x` of it, as a chunk holds its rows. The root is centred on the
//! origin, so a node's position follows from its path and nodes line up with
//! chunks. Native only for now.

use crate::{
    chunk::{Chunk, RowSums, SIDE, Transitions, next_cells},
    rule::Rule,
    sparse_board::{BlockGrid, CellRect, ChunkKey, SparseBoard, UnboundedRuleError},
};
use bevy::platform::collections::HashMap;
use std::{
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

/// A leaf: 8 × 8 cells.
const LEAF_LEVEL: u8 = 3;
/// The smallest node a step works on: 16 × 16 cells, whose middle 8 × 8 it
/// works out by stepping its rows for up to 4 generations.
const BASE_LEVEL: u8 = 4;
/// A chunk of the chunk plane: 64 × 64 cells.
const CHUNK_LEVEL: u8 = 6;
/// The largest root, from -2^61 to 2^61 each way: as far as the plane reaches.
const MAX_LEVEL: u8 = 62;
/// Nodes a table may hold before a step stops for want of room: at about 150
/// bytes a node with its entry, about 1.2 GB, near what a full chunk plane takes.
pub const TREE_NODES_MAX: usize = 1 << 23;

/// Returned by a step that would take cells further from the origin than the
/// plane reaches, which leaves the board as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfReach;

/// Why a step stopped before it finished. The board is left as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// The cells would go further from the origin than the plane reaches.
    OutOfReach,
    /// [`StepControl::cancel`] was called.
    Cancelled,
    /// The table would hold more nodes than its budget, even after letting go
    /// of everything earlier steps worked out.
    Full,
}

/// What a step on another thread is told and tells: whether to give up, how
/// many nodes it may make, and how far it has got.
#[derive(Debug)]
pub struct StepControl {
    cancelled: AtomicBool,
    done: AtomicU64,
    node_budget: usize,
}

impl StepControl {
    pub fn new(node_budget: usize) -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            done: AtomicU64::new(0),
            node_budget,
        }
    }

    /// Stops the step as soon as it next looks, leaving its board as it was.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Generations run so far: a step runs a power of two at a time.
    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }
}

/// A square of cells, stored once however often it appears.
struct Node {
    level: u8,
    population: u64,
    /// Of the cells alone, not where the node is stored, so equal squares hash
    /// equally in any store.
    hash: u64,
    cells: Cells,
    /// The middle half, `2^(level - 2)` generations on, once worked out.
    next: OnceLock<Arc<Node>>,
}

enum Cells {
    Leaf(u64),
    /// South-west, south-east, north-west, north-east.
    Inner([Arc<Node>; 4]),
}

impl Node {
    fn children(&self) -> &[Arc<Node>; 4] {
        match &self.cells {
            Cells::Inner(children) => children,
            Cells::Leaf(_) => unreachable!("a leaf has no children"),
        }
    }

    fn leaf(&self) -> u64 {
        match self.cells {
            Cells::Leaf(cells) => cells,
            Cells::Inner(_) => unreachable!("only a leaf holds cells itself"),
        }
    }

    fn address(&self) -> usize {
        self as *const Self as usize
    }
}

/// What finds a node in the table: its cells, or its children, which are in the
/// table themselves, so equal squares have the same children.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Leaf(u64),
    Inner([usize; 4]),
}

/// The nodes of one rule, and what each step worked out. The table owns every
/// node made, so what a step works out about one outlives the step: dropping
/// temporary nodes would lose their results and make steps work them out again
/// and again. [`TreeBoard::compact`] is what lets go of them.
struct Store {
    rule: Rule,
    transitions: Transitions,
    nodes: Mutex<HashMap<Key, Arc<Node>>>,
    /// How many nodes the table holds, readable without the lock.
    made: AtomicUsize,
    /// Steps shorter than a node's own, by node and the power of two.
    shorter: Mutex<HashMap<(usize, u8), Arc<Node>>>,
    /// The empty node of each level from [`LEAF_LEVEL`].
    empty: Vec<Arc<Node>>,
}

/// A node, or why a step stopped before making it.
type Built = Result<Arc<Node>, Stopped>;

/// The same function of each of nine nodes, stopping at the first that fails.
fn each_of_nine(
    parts: &[[Arc<Node>; 3]; 3],
    mut make: impl FnMut(&Arc<Node>) -> Built,
) -> Result<[[Arc<Node>; 3]; 3], Stopped> {
    let mut made = parts.clone();
    for (row, cells) in made.iter_mut().enumerate() {
        for (col, cell) in cells.iter_mut().enumerate() {
            *cell = make(&parts[row][col])?;
        }
    }
    Ok(made)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Row `y` of a leaf.
fn leaf_row(cells: u64, y: usize) -> u64 {
    cells >> (8 * y) & 0xff
}

/// The 8 × 8 cells of `rows` from column `x` and row `y`, as a leaf.
fn leaf_at(rows: &[u64; 16], x: usize, y: usize) -> u64 {
    (0..8).fold(0, |leaf, i| leaf | (rows[y + i] >> x & 0xff) << (8 * i))
}

/// A level-4 node's 16 rows of 16 cells.
fn rows16(node: &Node) -> [u64; 16] {
    let [sw, se, nw, ne] = node.children().each_ref().map(|child| child.leaf());
    std::array::from_fn(|row| {
        let (west, east, y) = if row < 8 {
            (sw, se, row)
        } else {
            (nw, ne, row - 8)
        };
        leaf_row(west, y) | leaf_row(east, y) << 8
    })
}

/// The 4 × 4 grandchildren of a node of level 5 or more, row by row from the
/// south and west to east.
fn grandchildren(node: &Node) -> [[Arc<Node>; 4]; 4] {
    let [sw, se, nw, ne] = node
        .children()
        .each_ref()
        .map(|child| child.children().clone());
    let ([a, b, c, d], [e, f, g, h], [i, j, k, l], [m, n, o, p]) = (sw, se, nw, ne);
    [[a, b, e, f], [c, d, g, h], [i, j, m, n], [k, l, o, p]]
}

impl Store {
    fn new(rule: Rule) -> Self {
        let mut store = Self {
            rule,
            transitions: Transitions::new(rule),
            nodes: Mutex::new(HashMap::default()),
            made: AtomicUsize::new(0),
            shorter: Mutex::new(HashMap::default()),
            empty: Vec::new(),
        };
        let mut empty = vec![store.leaf(0)];
        for _ in LEAF_LEVEL..MAX_LEVEL {
            let below = empty.last().expect("starts with the empty leaf").clone();
            empty.push(store.join(std::array::from_fn(|_| below.clone())));
        }
        store.empty = empty;
        store
    }

    fn empty(&self, level: u8) -> Arc<Node> {
        self.empty[usize::from(level - LEAF_LEVEL)].clone()
    }

    fn intern(&self, key: Key, make: impl FnOnce() -> Node) -> Arc<Node> {
        let mut nodes = lock(&self.nodes);
        let node = nodes.entry(key).or_insert_with(|| Arc::new(make())).clone();
        self.made.store(nodes.len(), Ordering::Relaxed);
        node
    }

    /// Whether a step has to stop: given up on, or the table past its budget.
    fn halt(&self, control: &StepControl) -> Result<(), Stopped> {
        if control.cancelled.load(Ordering::Relaxed) {
            return Err(Stopped::Cancelled);
        }
        if self.made.load(Ordering::Relaxed) > control.node_budget {
            return Err(Stopped::Full);
        }
        Ok(())
    }

    fn leaf(&self, cells: u64) -> Arc<Node> {
        self.intern(Key::Leaf(cells), || Node {
            level: LEAF_LEVEL,
            population: u64::from(cells.count_ones()),
            hash: mix(cells ^ 0x5851_f42d_4c95_7f2d),
            cells: Cells::Leaf(cells),
            next: OnceLock::new(),
        })
    }

    fn join(&self, children: [Arc<Node>; 4]) -> Arc<Node> {
        let key = Key::Inner(children.each_ref().map(|child| child.address()));
        self.intern(key, || {
            let level = children[0].level + 1;
            let (population, hash) = children.iter().enumerate().fold(
                (0u64, u64::from(level)),
                |(population, hash), (quadrant, child)| {
                    (
                        population.saturating_add(child.population),
                        mix(hash ^ child.hash.rotate_left(16 * quadrant as u32)),
                    )
                },
            );
            Node {
                level,
                population,
                hash,
                cells: Cells::Inner(children),
                next: OnceLock::new(),
            }
        })
    }

    /// The middle half of a node, as it is now.
    fn centre(&self, node: &Node) -> Arc<Node> {
        if node.level == BASE_LEVEL {
            return self.leaf(leaf_at(&rows16(node), 4, 4));
        }
        let g = grandchildren(node);
        self.join([
            g[1][1].clone(),
            g[1][2].clone(),
            g[2][1].clone(),
            g[2][2].clone(),
        ])
    }

    /// The node of level `level + 1` around this one, which is in its middle.
    fn expand(&self, node: &Node) -> Arc<Node> {
        let e = self.empty(node.level - 1);
        let [sw, se, nw, ne] = node.children().clone();
        self.join([
            self.join([e.clone(), e.clone(), e.clone(), sw]),
            self.join([e.clone(), e.clone(), se, e.clone()]),
            self.join([e.clone(), nw, e.clone(), e.clone()]),
            self.join([ne, e.clone(), e.clone(), e]),
        ])
    }

    /// The nine overlapping nodes one level down, centred on the grandchildren's
    /// corners, row by row from the south.
    fn overlapping(&self, node: &Node) -> [[Arc<Node>; 3]; 3] {
        let g = grandchildren(node);
        std::array::from_fn(|row| {
            std::array::from_fn(|col| {
                self.join([
                    g[row][col].clone(),
                    g[row][col + 1].clone(),
                    g[row + 1][col].clone(),
                    g[row + 1][col + 1].clone(),
                ])
            })
        })
    }

    /// Joins each 2 × 2 of a 3 × 3 into four nodes, and `then` each.
    fn quarters(
        &self,
        parts: &[[Arc<Node>; 3]; 3],
        mut then: impl FnMut(&Arc<Node>) -> Built,
    ) -> Built {
        let mut quarter = |row: usize, col: usize| {
            then(&self.join([
                parts[row][col].clone(),
                parts[row][col + 1].clone(),
                parts[row + 1][col].clone(),
                parts[row + 1][col + 1].clone(),
            ]))
        };
        let (sw, se) = (quarter(0, 0)?, quarter(0, 1)?);
        let (nw, ne) = (quarter(1, 0)?, quarter(1, 1)?);
        Ok(self.join([sw, se, nw, ne]))
    }

    /// A level-4 node's middle 8 × 8, `generations` (1 to 4) on, as a leaf.
    /// Each generation the rows that can still be worked out shrink by one on
    /// each side; the middle is left after 4.
    fn base(&self, node: &Node, generations: u32) -> Arc<Node> {
        let mut rows = rows16(node);
        for _ in 0..generations {
            let sums: [RowSums; 16] =
                std::array::from_fn(|row| RowSums::new(rows[row] << 1, rows[row], rows[row] >> 1));
            let mut next = [0; 16];
            for row in 1..15 {
                let around = [sums[row - 1], sums[row], sums[row + 1]];
                next[row] = next_cells(&around, &self.transitions) & 0xffff;
            }
            rows = next;
        }
        self.leaf(leaf_at(&rows, 4, 4))
    }

    /// The middle half of a node `2^(level - 2)` generations on: each of the
    /// nine overlapping nodes a quarter of the way, then the four made of their
    /// results the rest. A step that stops remembers nothing half done.
    fn next(&self, node: &Arc<Node>, control: &StepControl) -> Built {
        if node.population == 0 {
            return Ok(self.empty(node.level - 1));
        }
        if let Some(next) = node.next.get() {
            return Ok(next.clone());
        }
        self.halt(control)?;
        let next = if node.level == BASE_LEVEL {
            self.base(node, 4)
        } else {
            let parts = each_of_nine(&self.overlapping(node), |part| self.next(part, control))?;
            self.quarters(&parts, |quarter| self.next(quarter, control))?
        };
        // Another thread may have got there first, with the same result.
        Ok(node.next.get_or_init(|| next).clone())
    }

    /// The middle half of a node `2^power` generations on, which is at most
    /// [`next`](Self::next)'s. A shorter step takes the middles of the nine
    /// overlapping nodes as they are, and steps the four made of them.
    fn step(&self, node: &Arc<Node>, power: u8, control: &StepControl) -> Built {
        if node.population == 0 {
            return Ok(self.empty(node.level - 1));
        }
        if power + 2 == node.level {
            return self.next(node, control);
        }
        if node.level == BASE_LEVEL {
            return Ok(self.base(node, 1 << power));
        }
        let key = (node.address(), power);
        if let Some(result) = lock(&self.shorter).get(&key) {
            return Ok(result.clone());
        }
        self.halt(control)?;
        let parts = self
            .overlapping(node)
            .map(|row| row.map(|part| self.centre(&part)));
        let result = self.quarters(&parts, |quarter| self.step(quarter, power, control))?;
        lock(&self.shorter).insert(key, result.clone());
        Ok(result)
    }

    /// The same cells in this store, sharing what `copied` has copied already.
    fn copy(&self, node: &Node, copied: &mut HashMap<usize, Arc<Node>>) -> Arc<Node> {
        if let Some(copy) = copied.get(&node.address()) {
            return copy.clone();
        }
        let copy = match &node.cells {
            Cells::Leaf(cells) => self.leaf(*cells),
            Cells::Inner(children) => {
                self.join(children.each_ref().map(|child| self.copy(child, copied)))
            }
        };
        copied.insert(node.address(), copy.clone());
        copy
    }

    /// Nodes made since the store began.
    fn len(&self) -> usize {
        self.made.load(Ordering::Relaxed)
    }
}

/// A rectangle of cells with exclusive ends, wide enough that no sum overflows.
#[derive(Clone, Copy)]
struct Bounds {
    left: i128,
    bottom: i128,
    right: i128,
    top: i128,
}

impl Bounds {
    fn of(rect: CellRect) -> Self {
        Self {
            left: rect.left.into(),
            bottom: rect.bottom.into(),
            right: i128::from(rect.left) + rect.width as i128,
            top: i128::from(rect.bottom) + rect.height as i128,
        }
    }

    fn overlaps_x(&self, x: i64, size: i128) -> bool {
        i128::from(x) < self.right && i128::from(x) + size > self.left
    }

    fn overlaps_y(&self, y: i64, size: i128) -> bool {
        i128::from(y) < self.top && i128::from(y) + size > self.bottom
    }

    fn overlaps(&self, x: i64, y: i64, size: i128) -> bool {
        self.overlaps_x(x, size) && self.overlaps_y(y, size)
    }

    fn contains(&self, x: i64, y: i64) -> bool {
        self.overlaps(x, y, 1)
    }

    /// The cells of a leaf row from column `x` inside these bounds, as a byte.
    fn row_mask(&self, x: i64) -> u64 {
        let low = (self.left - i128::from(x)).clamp(0, 8);
        let high = (self.right - i128::from(x)).clamp(0, 8);
        if high <= low {
            return 0;
        }
        (1u64 << high) - (1u64 << low)
    }

    /// The cells of the leaf at `(x, y)` inside these bounds.
    fn leaf_mask(&self, x: i64, y: i64) -> u64 {
        let row = self.row_mask(x);
        (0..8)
            .filter(|&dy| self.overlaps_y(y + dy, 1))
            .fold(0, |mask, dy| mask | row << (8 * dy))
    }
}

#[derive(Clone, Copy)]
enum Edge {
    West,
    East,
    South,
    North,
}

/// The unbounded plane as a HashLife quadtree. Clones share their nodes and
/// what has been worked out about them.
#[derive(Clone)]
pub struct TreeBoard {
    store: Arc<Store>,
    root: Arc<Node>,
}

impl fmt::Debug for TreeBoard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeBoard")
            .field("rule", &self.store.rule)
            .field("level", &self.root.level)
            .field("population", &self.root.population)
            .finish_non_exhaustive()
    }
}

impl TreeBoard {
    pub fn new(rule: Rule) -> Result<Self, UnboundedRuleError> {
        if rule.births_from_nothing() {
            return Err(UnboundedRuleError);
        }
        let store = Arc::new(Store::new(rule));
        let root = store.empty(BASE_LEVEL);
        Ok(Self { store, root })
    }

    /// The chunk plane's cells and rule.
    pub fn from_sparse(board: &SparseBoard) -> Self {
        Self::from_sparse_within(board, &StepControl::new(usize::MAX))
            .expect("nothing to give up on and no budget to outgrow")
    }

    /// [`from_sparse`](Self::from_sparse), unless `control` gives up on it or
    /// the cells need more nodes than its budget, as a chaotic plane would.
    pub fn from_sparse_within(board: &SparseBoard, control: &StepControl) -> Result<Self, Stopped> {
        let mut tree = Self::new(board.rule()).expect("the plane refuses births from nothing");
        let mut keys: Vec<ChunkKey> = board.chunks().map(|(key, _)| key).collect();
        let fits = |level: u8| {
            let half = 1i128 << (level - 1);
            keys.iter().all(|&(x, y)| {
                let (x, y) = (i128::from(x) * SIDE as i128, i128::from(y) * SIDE as i128);
                -half <= x.min(y) && x.max(y) + SIDE as i128 <= half
            })
        };
        let level = (CHUNK_LEVEL + 1..=MAX_LEVEL)
            .find(|&level| fits(level))
            .expect("the plane reaches no further than the largest root");
        let half = -(1i64 << (level - 1));
        tree.root = tree.build(board, level, (half, half), &mut keys, control)?;
        tree.shrink();
        Ok(tree)
    }

    /// The node of `level` at `origin`, holding the chunks of `keys`, which all
    /// lie inside it.
    fn build(
        &self,
        board: &SparseBoard,
        level: u8,
        (x, y): (i64, i64),
        keys: &mut [ChunkKey],
        control: &StepControl,
    ) -> Built {
        if keys.is_empty() {
            return Ok(self.store.empty(level));
        }
        if level == CHUNK_LEVEL {
            self.store.halt(control)?;
            let chunk = board.chunk(keys[0]).expect("the key came from the plane");
            return Ok(self.chunk_part(chunk, CHUNK_LEVEL, 0, 0));
        }
        let half = 1i64 << (level - 1);
        let quadrant = |&(cx, cy): &ChunkKey| {
            usize::from(cx * SIDE as i64 >= x + half)
                | usize::from(cy * SIDE as i64 >= y + half) << 1
        };
        keys.sort_unstable_by_key(quadrant);
        let mut rest = keys;
        let mut children = Vec::with_capacity(4);
        for q in 0..4 {
            let count = rest.iter().take_while(|key| quadrant(key) == q).count();
            let (inside, after) = std::mem::take(&mut rest).split_at_mut(count);
            rest = after;
            let origin = (x + (q & 1) as i64 * half, y + (q >> 1) as i64 * half);
            children.push(self.build(board, level - 1, origin, inside, control)?);
        }
        let Ok(children) = <[Arc<Node>; 4]>::try_from(children) else {
            unreachable!("a node has four quadrants");
        };
        Ok(self.store.join(children))
    }

    /// The node of `level` at column `x` and row `y` of a chunk.
    fn chunk_part(&self, chunk: &Chunk, level: u8, x: usize, y: usize) -> Arc<Node> {
        if level == LEAF_LEVEL {
            return self.store.leaf((0..8).fold(0, |leaf, row| {
                leaf | (chunk[y + row] >> x & 0xff) << (8 * row)
            }));
        }
        let half = 1 << (level - 1);
        self.store.join([
            self.chunk_part(chunk, level - 1, x, y),
            self.chunk_part(chunk, level - 1, x + half, y),
            self.chunk_part(chunk, level - 1, x, y + half),
            self.chunk_part(chunk, level - 1, x + half, y + half),
        ])
    }

    /// The same cells and rule on the chunk plane.
    pub fn to_sparse(&self) -> SparseBoard {
        let root = self.root_at_least(CHUNK_LEVEL + 1);
        let mut chunks = Vec::new();
        let half = -(1i64 << (root.level - 1));
        collect_chunks(&root, (half, half), &mut chunks);
        SparseBoard::from_chunks(self.store.rule, chunks)
    }

    pub fn rule(&self) -> Rule {
        self.store.rule
    }

    /// Returns whether the rule changed. What was worked out under the old rule
    /// no longer holds, so the cells move to a store of their own.
    pub fn set_rule(&mut self, rule: Rule) -> Result<bool, UnboundedRuleError> {
        if rule.births_from_nothing() {
            return Err(UnboundedRuleError);
        }
        if rule == self.store.rule {
            return Ok(false);
        }
        self.move_to(Store::new(rule));
        Ok(true)
    }

    /// Drops everything worked out about the cells, keeping only the nodes they
    /// need, so memory falls back to what the pattern itself takes.
    pub fn compact(&mut self) {
        self.move_to(Store::new(self.store.rule));
    }

    /// A copy of the cells in a table of their own, holding nothing else, for a
    /// snapshot that mustn't keep everything this board's table made alive.
    pub fn compacted(&self) -> Self {
        let mut copy = self.clone();
        copy.compact();
        copy
    }

    fn move_to(&mut self, store: Store) {
        self.root = store.copy(&self.root, &mut HashMap::default());
        self.store = Arc::new(store);
    }

    /// [`compact`](Self::compact), keeping `working`, a root a step is on its
    /// way through, as well as the board's own. Returns `working` as copied.
    fn compact_with(&mut self, working: &Node) -> Arc<Node> {
        let store = Store::new(self.store.rule);
        let mut copied = HashMap::default();
        let working = store.copy(working, &mut copied);
        self.root = store.copy(&self.root, &mut copied);
        self.store = Arc::new(store);
        working
    }

    /// Nodes the store holds: this board's, its clones', and every one a step
    /// or an edit made since the last [`compact`](Self::compact).
    pub fn node_count(&self) -> usize {
        self.store.len()
    }

    /// Memory the cells' own nodes take, each counted once however often it
    /// appears, for keeping undo history within its budget. What steps worked
    /// out isn't counted: [`compact`](Self::compact) can always let go of it.
    pub fn bytes(&self) -> usize {
        fn walk(node: &Node, seen: &mut bevy::platform::collections::HashSet<usize>) {
            if node.population == 0 || !seen.insert(node.address()) {
                return;
            }
            if let Cells::Inner(children) = &node.cells {
                for child in children {
                    walk(child, seen);
                }
            }
        }
        let mut seen = bevy::platform::collections::HashSet::default();
        walk(&self.root, &mut seen);
        // Each node sits behind an `Arc`, with its two counts.
        seen.len() * (size_of::<Node>() + 2 * size_of::<usize>())
    }

    pub fn population(&self) -> u64 {
        self.root.population
    }

    /// The root grown to at least `level`, for walks that need it that large.
    fn root_at_least(&self, level: u8) -> Arc<Node> {
        let mut root = self.root.clone();
        while root.level < level {
            root = self.store.expand(&root);
        }
        root
    }

    fn origin(&self) -> i64 {
        -(1i64 << (self.root.level - 1))
    }

    /// Whether the root covers the cells of `bounds`.
    fn covers(&self, bounds: &Bounds) -> bool {
        let half = 1i128 << (self.root.level - 1);
        -half <= bounds.left.min(bounds.bottom) && bounds.right.max(bounds.top) <= half
    }

    /// Takes the root down to the smallest that holds the cells, so equal cells
    /// give the same root.
    fn shrink(&mut self) {
        while self.root.level > BASE_LEVEL {
            let centre = self.store.centre(&self.root);
            if centre.population != self.root.population {
                break;
            }
            self.root = centre;
        }
    }

    /// Runs `generations` generations, a power of two at a time. If the cells
    /// would go out of reach, none run.
    pub fn advance(&mut self, generations: u64) -> Result<(), OutOfReach> {
        self.advance_within(generations, &StepControl::new(usize::MAX))
            .map_err(|stopped| {
                debug_assert_eq!(stopped, Stopped::OutOfReach);
                OutOfReach
            })
    }

    /// [`advance`](Self::advance), unless `control` gives up on it or the
    /// table outgrows its budget: then none run. Before each power of two, a
    /// table past half its budget lets go of what earlier steps worked out, and
    /// a step that runs out of room tries once more from a table that has.
    pub fn advance_within(
        &mut self,
        generations: u64,
        control: &StepControl,
    ) -> Result<(), Stopped> {
        let mut root = self.root.clone();
        let mut done = 0;
        for power in 0..u64::BITS as u8 {
            if generations >> power & 1 == 0 {
                continue;
            }
            if self.store.len() > control.node_budget / 2 {
                root = self.compact_with(&root);
            }
            root = match self.step_root(root.clone(), power, control) {
                Err(Stopped::Full) => {
                    root = self.compact_with(&root);
                    self.step_root(root, power, control)?
                }
                stepped => stepped?,
            };
            done += 1 << power;
            control.done.store(done, Ordering::Relaxed);
        }
        self.root = root;
        self.shrink();
        Ok(())
    }

    /// The root `2^power` generations on. The cells must sit in the middle
    /// quarter of a root of level `power + 3` or more first: then they can travel
    /// `2^power` cells and still be in the middle half a step keeps. A level-4
    /// root has no quarter to look at, so the root starts from level 5.
    fn step_root(&self, mut root: Arc<Node>, power: u8, control: &StepControl) -> Built {
        while root.level < (power + 3).max(BASE_LEVEL + 1)
            || self.store.centre(&self.store.centre(&root)).population != root.population
        {
            if root.level == MAX_LEVEL {
                return Err(Stopped::OutOfReach);
            }
            root = self.store.expand(&root);
        }
        self.store.step(&root, power, control)
    }

    /// Identifies the cells: equal cells give the same value in any store, and
    /// different cells almost surely don't.
    pub fn fingerprint(&self) -> u64 {
        let mut root = self.root.clone();
        while root.level > BASE_LEVEL {
            let centre = self.store.centre(&root);
            if centre.population != root.population {
                break;
            }
            root = centre;
        }
        root.hash
    }

    pub fn is_alive(&self, x: i64, y: i64) -> bool {
        if !self.covers(&Bounds::of(CellRect {
            left: x,
            bottom: y,
            width: 1,
            height: 1,
        })) {
            return false;
        }
        let (mut node, mut origin) = (&self.root, (self.origin(), self.origin()));
        loop {
            match &node.cells {
                Cells::Leaf(cells) => {
                    let (dx, dy) = ((x - origin.0) as usize, (y - origin.1) as usize);
                    return leaf_row(*cells, dy) >> dx & 1 != 0;
                }
                Cells::Inner(children) => {
                    let half = 1i64 << (node.level - 1);
                    let (east, north) = (x >= origin.0 + half, y >= origin.1 + half);
                    origin.0 += i64::from(east) * half;
                    origin.1 += i64::from(north) * half;
                    node = &children[usize::from(east) | usize::from(north) << 1];
                }
            }
        }
    }

    /// Rewrites the leaves `bounds` touches with `rewrite(x, y, cells)`, growing
    /// the root to cover them first, as far as the plane reaches.
    fn rewrite(&mut self, bounds: Bounds, rewrite: &mut dyn FnMut(i64, i64, u64) -> u64) {
        while !self.covers(&bounds) && self.root.level < MAX_LEVEL {
            self.root = self.store.expand(&self.root);
        }
        let origin = self.origin();
        self.root = self.rewrite_node(&self.root, (origin, origin), &bounds, rewrite);
    }

    fn rewrite_node(
        &self,
        node: &Arc<Node>,
        (x, y): (i64, i64),
        bounds: &Bounds,
        rewrite: &mut dyn FnMut(i64, i64, u64) -> u64,
    ) -> Arc<Node> {
        if !bounds.overlaps(x, y, 1i128 << node.level) {
            return node.clone();
        }
        match &node.cells {
            Cells::Leaf(cells) => self.store.leaf(rewrite(x, y, *cells)),
            Cells::Inner(children) => {
                let half = 1i64 << (node.level - 1);
                let mut quadrant = 0;
                let rewritten = children.each_ref().map(|child| {
                    let origin = (x + (quadrant & 1) * half, y + (quadrant >> 1) * half);
                    quadrant += 1;
                    self.rewrite_node(child, origin, bounds, rewrite)
                });
                if rewritten
                    .iter()
                    .zip(children)
                    .all(|(new, old)| Arc::ptr_eq(new, old))
                {
                    return node.clone();
                }
                self.store.join(rewritten)
            }
        }
    }

    /// Sets one cell, and returns whether it changed.
    pub fn set(&mut self, x: i64, y: i64, alive: bool) -> bool {
        let before = self.root.population;
        let rect = CellRect {
            left: x,
            bottom: y,
            width: 1,
            height: 1,
        };
        let bounds = Bounds::of(rect);
        self.rewrite(bounds, &mut |left, bottom, cells| {
            let mask = bounds.leaf_mask(left, bottom);
            if alive { cells | mask } else { cells & !mask }
        });
        before != self.root.population
    }

    /// Brings to life the `len` cells from `(x, y)` eastwards.
    pub fn populate_run(&mut self, x: i64, y: i64, len: usize) {
        let bounds = Bounds::of(CellRect {
            left: x,
            bottom: y,
            width: len,
            height: 1,
        });
        self.rewrite(bounds, &mut |left, bottom, cells| {
            cells | bounds.leaf_mask(left, bottom)
        });
    }

    /// Kills every live cell in `rect`, and returns how many there were.
    pub fn clear_rect(&mut self, rect: CellRect) -> usize {
        let before = self.root.population;
        let bounds = Bounds::of(rect);
        self.rewrite(bounds, &mut |left, bottom, cells| {
            cells & !bounds.leaf_mask(left, bottom)
        });
        self.shrink();
        usize::try_from(before - self.root.population).unwrap_or(usize::MAX)
    }

    /// Replaces every cell of `rect`, asking `alive` about each in turn, row by
    /// row from the lowest and left to right, as the chunk plane does.
    pub fn replace_rect(&mut self, rect: CellRect, mut alive: impl FnMut() -> bool) {
        let words = rect.width.div_ceil(64);
        let mut drawn = vec![0u64; words * rect.height];
        for row in 0..rect.height {
            for col in 0..rect.width {
                drawn[row * words + col / 64] |= u64::from(alive()) << (col % 64);
            }
        }
        let bounds = Bounds::of(rect);
        self.rewrite(bounds, &mut |left, bottom, cells| {
            let mask = bounds.leaf_mask(left, bottom);
            let mut cells = cells & !mask;
            for bit in crate::chunk::bits(mask) {
                let col = (left + (bit % 8) as i64 - rect.left) as usize;
                let row = (bottom + (bit / 8) as i64 - rect.bottom) as usize;
                cells |= (drawn[row * words + col / 64] >> (col % 64) & 1) << bit;
            }
            cells
        });
        self.shrink();
    }

    pub fn clear(&mut self) -> bool {
        let had = self.root.population > 0;
        self.root = self.store.empty(BASE_LEVEL);
        had
    }

    /// Inclusive bounds of the live cells. Each node's extent is worked out
    /// once, however often it appears.
    pub fn live_bounds(&self) -> Option<((i64, i64), (i64, i64))> {
        let origin = self.origin();
        let edge = |edge| {
            let offset = extreme(&self.root, edge, &mut HashMap::default())?;
            Some(origin + offset as i64)
        };
        Some((
            (edge(Edge::West)?, edge(Edge::South)?),
            (edge(Edge::East)?, edge(Edge::North)?),
        ))
    }

    /// Chunks the chunk plane would need for these cells.
    pub fn chunk_count(&self) -> usize {
        let root = self.root_at_least(CHUNK_LEVEL + 1);
        usize::try_from(count_chunks(&root, &mut HashMap::default())).unwrap_or(usize::MAX)
    }

    /// Calls `visit` with the column and row of each block of the grid holding a
    /// live cell, perhaps more than once. A node no larger than a block is all
    /// its block needs to know about, so the cost follows the blocks, not the cells.
    pub fn for_each_live_block(&self, grid: BlockGrid, mut visit: impl FnMut(usize, usize)) {
        let block = 1i128 << grid.level;
        let area = Bounds {
            left: grid.left.into(),
            bottom: grid.bottom.into(),
            right: i128::from(grid.left) + grid.width as i128 * block,
            top: i128::from(grid.bottom) + grid.height as i128 * block,
        };
        let origin = self.origin();
        visit_blocks(&self.root, (origin, origin), grid.level, &area, &mut visit);
    }

    /// Calls `visit` with each run of live cells as `(x, y, length)`, row by row
    /// from the lowest and left to right, the order RLE wants them in.
    pub fn for_each_live_run(&self, visit: impl FnMut(i64, i64, usize)) {
        let half = 1usize << (self.root.level - 1);
        self.for_each_live_run_in(
            CellRect {
                left: self.origin(),
                bottom: self.origin(),
                width: half * 2,
                height: half * 2,
            },
            visit,
        );
    }

    /// The same for the runs inside `rect`, cut off at its sides. Only rows of
    /// nodes with live cells are walked, so empty space between them is free.
    pub fn for_each_live_run_in(&self, rect: CellRect, mut visit: impl FnMut(i64, i64, usize)) {
        let bounds = Bounds::of(rect);
        let origin = self.origin();
        let size = 1i128 << self.root.level;
        if self.root.population > 0 && bounds.overlaps(origin, origin, size) {
            strip_runs(&[(&*self.root, origin)], origin, &bounds, &mut visit);
        }
    }
}

fn collect_chunks(node: &Node, (x, y): (i64, i64), chunks: &mut Vec<(ChunkKey, Chunk)>) {
    if node.population == 0 {
        return;
    }
    if node.level == CHUNK_LEVEL {
        let mut chunk = [0; SIDE];
        fill_chunk(node, 0, 0, &mut chunk);
        chunks.push(((x >> CHUNK_LEVEL, y >> CHUNK_LEVEL), chunk));
        return;
    }
    let half = 1i64 << (node.level - 1);
    for (quadrant, child) in node.children().iter().enumerate() {
        let origin = (
            x + (quadrant & 1) as i64 * half,
            y + (quadrant >> 1) as i64 * half,
        );
        collect_chunks(child, origin, chunks);
    }
}

fn fill_chunk(node: &Node, x: usize, y: usize, chunk: &mut Chunk) {
    match &node.cells {
        Cells::Leaf(cells) => {
            for row in 0..8 {
                chunk[y + row] |= leaf_row(*cells, row) << x;
            }
        }
        Cells::Inner(children) => {
            let half = 1 << (node.level - 1);
            for (quadrant, child) in children.iter().enumerate() {
                fill_chunk(
                    child,
                    x + (quadrant & 1) * half,
                    y + (quadrant >> 1) * half,
                    chunk,
                );
            }
        }
    }
}

fn count_chunks(node: &Node, counted: &mut HashMap<usize, u64>) -> u64 {
    if node.population == 0 {
        return 0;
    }
    if node.level == CHUNK_LEVEL {
        return 1;
    }
    if let Some(&count) = counted.get(&node.address()) {
        return count;
    }
    let count = node.children().iter().fold(0u64, |count, child| {
        count.saturating_add(count_chunks(child, counted))
    });
    counted.insert(node.address(), count);
    count
}

/// How far into a node its live cells reach towards `edge`, from its south-west
/// corner.
fn extreme(node: &Node, edge: Edge, found: &mut HashMap<usize, Option<u64>>) -> Option<u64> {
    if node.population == 0 {
        return None;
    }
    if let Cells::Leaf(cells) = node.cells {
        let columns = (0..8).fold(0, |columns, row| columns | leaf_row(cells, row));
        let rows = (0..8).fold(0u64, |rows, row| {
            rows | u64::from(leaf_row(cells, row) != 0) << row
        });
        return Some(u64::from(match edge {
            Edge::West => columns.trailing_zeros(),
            Edge::East => 63 - columns.leading_zeros(),
            Edge::South => rows.trailing_zeros(),
            Edge::North => 63 - rows.leading_zeros(),
        }));
    }
    if let Some(&reach) = found.get(&node.address()) {
        return reach;
    }
    let half = 1u64 << (node.level - 1);
    // The quadrants on the edge's side and their offset, then the other two.
    let (near, near_offset, far, far_offset, lowest) = match edge {
        Edge::West => ([0, 2], 0, [1, 3], half, true),
        Edge::East => ([1, 3], half, [0, 2], 0, false),
        Edge::South => ([0, 1], 0, [2, 3], half, true),
        Edge::North => ([2, 3], half, [0, 1], 0, false),
    };
    let children = node.children();
    let mut side = |[a, b]: [usize; 2], offset: u64| {
        let (a, b) = (
            extreme(&children[a], edge, found),
            extreme(&children[b], edge, found),
        );
        let reach = match (a, b) {
            (Some(a), Some(b)) => Some(if lowest { a.min(b) } else { a.max(b) }),
            (a, b) => a.or(b),
        };
        reach.map(|reach| reach + offset)
    };
    let reach = side(near, near_offset).or_else(|| side(far, far_offset));
    found.insert(node.address(), reach);
    reach
}

fn visit_blocks(
    node: &Node,
    (x, y): (i64, i64),
    level: u32,
    area: &Bounds,
    visit: &mut impl FnMut(usize, usize),
) {
    if node.population == 0 || !area.overlaps(x, y, 1i128 << node.level) {
        return;
    }
    let block = |x: i64, y: i64| {
        (
            ((i128::from(x) - area.left) >> level) as usize,
            ((i128::from(y) - area.bottom) >> level) as usize,
        )
    };
    if u32::from(node.level) <= level {
        // Nodes line up with blocks, so this one lies in a single block.
        let (col, row) = block(x, y);
        visit(col, row);
        return;
    }
    match &node.cells {
        Cells::Leaf(cells) => {
            for bit in crate::chunk::bits(*cells) {
                let (cx, cy) = (x + (bit % 8) as i64, y + (bit / 8) as i64);
                if area.contains(cx, cy) {
                    let (col, row) = block(cx, cy);
                    visit(col, row);
                }
            }
        }
        Cells::Inner(children) => {
            let half = 1i64 << (node.level - 1);
            for (quadrant, child) in children.iter().enumerate() {
                let origin = (
                    x + (quadrant & 1) as i64 * half,
                    y + (quadrant >> 1) as i64 * half,
                );
                visit_blocks(child, origin, level, area, visit);
            }
        }
    }
}

/// Visits the runs of a strip of nodes of one level, west to east from `x`,
/// whose rows start at `y`: the lower half of each first, then the upper.
fn strip_runs(
    nodes: &[(&Node, i64)],
    y: i64,
    bounds: &Bounds,
    visit: &mut impl FnMut(i64, i64, usize),
) {
    let level = nodes[0].0.level;
    if level == LEAF_LEVEL {
        for row in 0..8 {
            let row_y = y + row as i64;
            if !bounds.overlaps_y(row_y, 1) {
                continue;
            }
            // A run carries on into the next leaf if it reaches the edge.
            let mut pending: Option<(i64, usize)> = None;
            for &(leaf, x) in nodes {
                let mut cells = leaf_row(leaf.leaf(), row) & bounds.row_mask(x);
                while cells != 0 {
                    let start = cells.trailing_zeros();
                    let length = (!(cells >> start)).trailing_zeros();
                    cells &= !(((1u64 << length) - 1) << start);
                    let run_x = x + i64::from(start);
                    pending = match pending {
                        Some((at, len)) if at + len as i64 == run_x => {
                            Some((at, len + length as usize))
                        }
                        Some((at, len)) => {
                            visit(at, row_y, len);
                            Some((run_x, length as usize))
                        }
                        None => Some((run_x, length as usize)),
                    };
                }
            }
            if let Some((at, len)) = pending {
                visit(at, row_y, len);
            }
        }
        return;
    }
    let half = 1i64 << (level - 1);
    for (row_y, quadrants) in [(y, [0, 1]), (y + half, [2, 3])] {
        if !bounds.overlaps_y(row_y, half.into()) {
            continue;
        }
        let strip: Vec<(&Node, i64)> = nodes
            .iter()
            .flat_map(|&(node, x)| {
                quadrants.map(|quadrant| {
                    (
                        &*node.children()[quadrant],
                        x + (quadrant & 1) as i64 * half,
                    )
                })
            })
            .filter(|&(child, x)| child.population > 0 && bounds.overlaps_x(x, half.into()))
            .collect();
        if !strip.is_empty() {
            strip_runs(&strip, row_y, bounds, visit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn plane(cells: impl IntoIterator<Item = (i64, i64)>, rule: Rule) -> SparseBoard {
        let mut board = SparseBoard::default();
        board.set_rule(rule).unwrap();
        for (x, y) in cells {
            board.populate(x, y);
        }
        board
    }

    fn sorted(cells: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
        let mut cells: Vec<_> = cells.into_iter().collect();
        cells.sort_unstable();
        cells
    }

    /// The tree's cells, from its runs, checking they come in RLE's order.
    fn tree_cells(tree: &TreeBoard) -> Vec<(i64, i64)> {
        let mut cells = Vec::new();
        let mut last: Option<(i64, i64)> = None;
        tree.for_each_live_run(|x, y, len| {
            assert!(len > 0);
            if let Some((end, row)) = last {
                assert!(
                    row < y || row == y && end < x,
                    "runs out of order or touching"
                );
            }
            last = Some((x + len as i64, y));
            cells.extend((0..len as i64).map(|dx| (x + dx, y)));
        });
        sorted(cells)
    }

    fn soup(
        rng: &mut fastrand::Rng,
        count: usize,
        (x, y): (i64, i64),
        spread: i64,
    ) -> Vec<(i64, i64)> {
        (0..count)
            .map(|_| (x + rng.i64(-spread..spread), y + rng.i64(-spread..spread)))
            .collect()
    }

    /// A rule with each count in `birth` and `survival` with probability one
    /// half, other than births from nothing.
    fn random_rule(rng: &mut fastrand::Rng) -> Rule {
        let mut counts = |from: u8| {
            (from..=8)
                .filter(|_| rng.bool())
                .map(|count| char::from(b'0' + count))
                .collect::<String>()
        };
        let (birth, survival) = (counts(1), counts(0));
        Rule::parse(&format!("B{birth}/S{survival}")).unwrap()
    }

    #[test]
    fn advancing_matches_stepping_the_chunk_plane_under_many_rules() {
        let mut rng = fastrand::Rng::with_seed(11);
        let named = ["B3/S23", "B36/S23", "B3678/S34678", "B2/S", "B35678/S5678"];
        let rules: Vec<Rule> = named
            .iter()
            .map(|rule| Rule::parse(rule).unwrap())
            .chain((0..4).map(|_| random_rule(&mut rng)))
            .collect();
        for rule in rules {
            let start = soup(&mut rng, 500, (37, -21), 30);
            let mut board = plane(start.iter().copied(), rule);
            let mut tree = TreeBoard::from_sparse(&board);
            assert_eq!(tree_cells(&tree), sorted(board.live_cells()));
            let mut generation = 0;
            for checkpoint in [1, 2, 3, 4, 5, 7, 8, 13, 16, 31, 64, 100] {
                for _ in generation..checkpoint {
                    board.step();
                }
                tree.advance(checkpoint - generation).unwrap();
                generation = checkpoint;
                assert_eq!(
                    tree_cells(&tree),
                    sorted(board.live_cells()),
                    "{rule} at generation {generation}"
                );
                assert_eq!(tree.population(), board.live_cells_count() as u64);
            }
        }
    }

    #[test]
    fn cells_survive_the_trip_to_the_chunk_plane_and_back() {
        let reach = (1i64 << 61) - 1;
        let mut rng = fastrand::Rng::with_seed(3);
        let mut cells = soup(&mut rng, 300, (0, 0), 70);
        cells.extend([
            (-reach, reach),
            (reach, -reach),
            (1 << 40, -(1 << 33)),
            (-1, -1),
            (63, 64),
        ]);
        let board = plane(cells.iter().copied(), Rule::parse("B36/S23").unwrap());
        let tree = TreeBoard::from_sparse(&board);
        assert_eq!(tree.rule(), board.rule());
        assert_eq!(tree_cells(&tree), sorted(board.live_cells()));
        let back = tree.to_sparse();
        assert_eq!(sorted(back.live_cells()), sorted(board.live_cells()));
        assert_eq!(back.live_cells_count(), board.live_cells_count());
        assert_eq!(back.rule(), board.rule());
        for &(x, y) in &cells {
            assert!(tree.is_alive(x, y));
            assert_eq!(tree.is_alive(x, y + 1), board.is_alive(x, y + 1));
        }
        assert!(!tree.is_alive(i64::MAX, i64::MIN));
    }

    #[test]
    fn queries_match_the_chunk_plane() {
        let mut rng = fastrand::Rng::with_seed(5);
        let mut cells = soup(&mut rng, 2000, (10, -40), 150);
        cells.extend(soup(&mut rng, 50, (5000, 7000), 20));
        let board = plane(cells, Rule::LIFE);
        let tree = TreeBoard::from_sparse(&board);
        assert_eq!(tree.live_bounds(), board.live_bounds());
        assert_eq!(tree.chunk_count(), board.chunk_count());
        assert_eq!(tree.population(), board.live_cells_count() as u64);

        let bounds = board.live_bounds().unwrap();
        for side in [16, 64, 256, 1024] {
            let grids = [
                BlockGrid::covering(bounds, side),
                BlockGrid::covering(((-37, -90), (120, 33)), side),
            ];
            for grid in grids {
                let mut from_tree = HashSet::new();
                tree.for_each_live_block(grid, |col, row| {
                    from_tree.insert((col, row));
                });
                let mut from_board = HashSet::new();
                board.for_each_live_block(grid, |col, row| {
                    from_board.insert((col, row));
                });
                assert_eq!(from_tree, from_board, "{grid:?}");
            }
        }

        for _ in 0..40 {
            let rect = CellRect {
                left: rng.i64(-200..200),
                bottom: rng.i64(-250..150),
                width: rng.usize(0..300),
                height: rng.usize(0..300),
            };
            let (mut from_tree, mut from_board) = (Vec::new(), Vec::new());
            tree.for_each_live_run_in(rect, |x, y, len| {
                from_tree.extend((0..len as i64).map(|dx| (x + dx, y)));
            });
            board.for_each_live_run_in(rect, |x, y, len| {
                from_board.extend((0..len as i64).map(|dx| (x + dx, y)));
            });
            assert_eq!(sorted(from_tree), sorted(from_board), "{rect:?}");
        }
        let empty = TreeBoard::new(Rule::LIFE).unwrap();
        assert_eq!(empty.live_bounds(), None);
        assert_eq!(empty.chunk_count(), 0);
    }

    #[test]
    fn edits_match_the_chunk_plane() {
        let mut rng = fastrand::Rng::with_seed(9);
        let mut board = SparseBoard::default();
        let mut tree = TreeBoard::new(Rule::LIFE).unwrap();
        for round in 0..300 {
            let (x, y) = (rng.i64(-300..300), rng.i64(-300..300));
            match rng.u8(0..5) {
                0 => assert_eq!(tree.set(x, y, true), board.populate(x, y)),
                1 => assert_eq!(tree.set(x, y, false), board.depopulate(x, y)),
                2 => {
                    let len = rng.usize(0..200);
                    tree.populate_run(x, y, len);
                    board.populate_run(x, y, len);
                }
                3 => {
                    let rect = CellRect {
                        left: x,
                        bottom: y,
                        width: rng.usize(0..120),
                        height: rng.usize(0..120),
                    };
                    assert_eq!(tree.clear_rect(rect), board.clear_rect(rect));
                }
                _ => {
                    let rect = CellRect {
                        left: x,
                        bottom: y,
                        width: rng.usize(0..90),
                        height: rng.usize(0..90),
                    };
                    let seed = rng.u64(..);
                    let mut draws = fastrand::Rng::with_seed(seed);
                    tree.replace_rect(rect, || draws.u8(0..3) == 0);
                    let mut draws = fastrand::Rng::with_seed(seed);
                    board.replace_rect(rect, || draws.u8(0..3) == 0);
                }
            }
            if round % 10 == 0 {
                assert_eq!(
                    tree_cells(&tree),
                    sorted(board.live_cells()),
                    "round {round}"
                );
            }
            assert_eq!(
                tree.population(),
                board.live_cells_count() as u64,
                "round {round}"
            );
        }
        assert_eq!(tree.clear(), board.clear());
        assert_eq!(tree.population(), 0);
        assert!(!tree.clear());
    }

    #[test]
    fn equal_cells_have_equal_fingerprints_whatever_their_history() {
        let glider = [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)];
        let tree_of = |cells: &[(i64, i64)]| {
            TreeBoard::from_sparse(&plane(cells.iter().copied(), Rule::LIFE))
        };
        let mut flown = tree_of(&glider);
        // Rows count upwards here, so this glider moves a cell east and a cell
        // north every 4 generations.
        flown.advance(4 * 1000).unwrap();
        let placed = tree_of(&glider.map(|(x, y)| (x + 1000, y + 1000)));
        assert_eq!(flown.fingerprint(), placed.fingerprint());
        assert_eq!(tree_cells(&flown), tree_cells(&placed));

        let mut edited = placed.clone();
        edited.set(1 << 40, 0, true);
        assert_ne!(edited.fingerprint(), placed.fingerprint());
        edited.set(1 << 40, 0, false);
        assert_eq!(edited.fingerprint(), placed.fingerprint());
        edited.compact();
        assert_eq!(edited.fingerprint(), placed.fingerprint());
        assert_ne!(tree_of(&glider).fingerprint(), placed.fingerprint());
    }

    #[test]
    fn the_gosper_gun_fires_a_glider_every_30_generations_however_far_ahead() {
        let patterns = crate::patterns::Pattern::builtins();
        let gun = patterns
            .iter()
            .find(|pattern| pattern.name == "Gosper glider gun")
            .unwrap();
        let cells: Vec<_> = gun
            .cells
            .iter()
            .map(|&(x, y)| (x as i64, -(y as i64)))
            .collect();
        let mut board = plane(cells, Rule::LIFE);
        let run_periods = |board: &mut SparseBoard, periods: usize| {
            for _ in 0..30 * periods {
                board.step();
            }
            board.live_cells_count() as u64
        };
        let tree = TreeBoard::from_sparse(&board);
        let after_4 = run_periods(&mut board, 4);
        let after_8 = run_periods(&mut board, 4);
        // Each period adds a glider of 5 cells, the gun back as it was.
        assert_eq!(after_8 - after_4, 4 * 5);
        let at_start = after_4 - 4 * 5;
        let periods = 1u64 << 20;
        let mut far = tree.clone();
        far.advance(30 * periods).unwrap();
        assert_eq!(far.population(), at_start + 5 * periods);
    }

    #[test]
    fn the_r_pentomino_settles_at_generation_1103_with_116_cells() {
        let r = [(1, 0), (2, 0), (0, 1), (1, 1), (1, 2)];
        let mut board = plane(r, Rule::LIFE);
        let mut tree = TreeBoard::from_sparse(&board);
        tree.advance(1103).unwrap();
        for _ in 0..1103 {
            board.step();
        }
        assert_eq!(tree.population(), 116);
        assert_eq!(tree_cells(&tree), sorted(board.live_cells()));
        // Only its six gliders move on from there.
        tree.advance(1 << 30).unwrap();
        assert_eq!(tree.population(), 116);
    }

    #[test]
    fn a_step_out_of_reach_leaves_the_board_as_it_was() {
        let glider = [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)];
        let mut tree = TreeBoard::from_sparse(&plane(glider, Rule::LIFE));
        let before = tree.fingerprint();
        assert_eq!(tree.advance(u64::MAX), Err(OutOfReach));
        assert_eq!(tree.fingerprint(), before);
        assert_eq!(tree_cells(&tree), sorted(glider));
    }

    #[test]
    fn a_step_given_up_on_or_out_of_room_leaves_the_board_as_it_was() {
        let mut rng = fastrand::Rng::with_seed(13);
        let mut board = plane(soup(&mut rng, 400, (0, 0), 30), Rule::LIFE);
        let mut tree = TreeBoard::from_sparse(&board);
        let start = sorted(board.live_cells());

        let given_up = StepControl::new(usize::MAX);
        given_up.cancel();
        assert_eq!(tree.advance_within(300, &given_up), Err(Stopped::Cancelled));
        assert_eq!(tree_cells(&tree), start);
        let cramped = StepControl::new(300);
        assert_eq!(tree.advance_within(300, &cramped), Err(Stopped::Full));
        assert_eq!(tree_cells(&tree), start);

        // Nothing half worked out by the steps that stopped is remembered.
        let control = StepControl::new(usize::MAX);
        tree.advance_within(300, &control).unwrap();
        assert_eq!(control.done(), 300);
        for _ in 0..300 {
            board.step();
        }
        assert_eq!(tree_cells(&tree), sorted(board.live_cells()));
    }

    #[test]
    fn building_a_tree_too_big_for_its_budget_stops() {
        let mut rng = fastrand::Rng::with_seed(17);
        let board = plane(soup(&mut rng, 3000, (0, 0), 400), Rule::LIFE);
        assert_eq!(
            TreeBoard::from_sparse_within(&board, &StepControl::new(200)).err(),
            Some(Stopped::Full)
        );
        let given_up = StepControl::new(usize::MAX);
        given_up.cancel();
        assert_eq!(
            TreeBoard::from_sparse_within(&board, &given_up).err(),
            Some(Stopped::Cancelled)
        );
        let tree = TreeBoard::from_sparse_within(&board, &StepControl::new(usize::MAX)).unwrap();
        assert_eq!(tree_cells(&tree), sorted(board.live_cells()));
    }

    #[test]
    fn a_compacted_copy_keeps_its_cells_and_nothing_else() {
        let mut rng = fastrand::Rng::with_seed(19);
        let mut tree = TreeBoard::from_sparse(&plane(soup(&mut rng, 600, (0, 0), 40), Rule::LIFE));
        tree.advance(500).unwrap();
        let copy = tree.compacted();
        assert!(copy.node_count() < tree.node_count());
        assert_eq!(tree_cells(&copy), tree_cells(&tree));
        assert_eq!(copy.fingerprint(), tree.fingerprint());
    }

    #[test]
    fn a_rule_change_keeps_the_cells_and_refuses_births_from_nothing() {
        let mut tree = TreeBoard::from_sparse(&plane([(0, 0), (1, 0), (2, 0)], Rule::LIFE));
        assert_eq!(
            tree.set_rule(Rule::parse("B0/S23").unwrap()),
            Err(UnboundedRuleError)
        );
        assert_eq!(tree.set_rule(Rule::LIFE), Ok(false));
        let seeds = Rule::parse("B2/S").unwrap();
        assert_eq!(tree.set_rule(seeds), Ok(true));
        assert_eq!(tree.rule(), seeds);
        assert_eq!(tree_cells(&tree), vec![(0, 0), (1, 0), (2, 0)]);
        assert!(TreeBoard::new(Rule::parse("B0/S8").unwrap()).is_err());
    }
}
