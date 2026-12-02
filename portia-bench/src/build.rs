//! What the build benchmarks measure: one build of [`N`] calls to one
//! node-creating entrypoint, into a graph of a given [`Size`].
//!
//! Each entrypoint is an [`Entry`]. Its setup builds whatever its calls
//! consume, N of each since streams are affine, and reserves room for the
//! nodes the calls make; its run is the measured build. The reasons are in
//! the regression bench's `build_benches` module.

use portia::{
    BuildContext, Builder, Cell, CellLoop, CollectionPolicy, Input, Lift, Local, Runtime, Shared,
    Source, State, StateLoop, Stream, StreamLoop, Trace,
};

use crate::Frame;

/// Calls in one measured build: enough that a build's fixed cost, about a
/// quarter of one hold's, is under half a percent of what is measured.
pub const N: usize = 100;

/// The graph a measured build goes into.
#[derive(Clone, Copy, Debug)]
pub enum Size {
    /// A fresh runtime.
    Empty,
    /// The frame shape's 10,002 nodes.
    Frame,
}

impl Size {
    /// A runtime of this size that collects only when asked.
    pub fn runtime(self) -> Runtime {
        let mut graph = match self {
            Size::Empty => Runtime::local(),
            Size::Frame => Frame::new().graph,
        };
        graph.set_collection_policy(CollectionPolicy::Manual);
        graph
    }
}

/// One node-creating entrypoint: what its measured build needs, and the
/// build.
pub trait Entry: Sized {
    /// Nodes one call makes, as `Runtime::live_nodes` counts them.
    const NODES: usize;

    /// A runtime of `size`, the N calls' prerequisites, and room for the
    /// `N * NODES` nodes they make.
    fn setup(size: Size) -> Self;

    /// The measured build: N calls.
    fn run(&mut self);

    fn runtime(&self) -> &Runtime;
}

/// N calls to one entrypoint: the runtime, a prerequisite for each call,
/// and what each call made, kept so the measured build drops nothing.
pub struct Calls<P, M> {
    graph: Runtime,
    prerequisites: Vec<P>,
    made: Vec<M>,
}

impl<P: Trace + 'static, M> Calls<P, M> {
    /// A runtime of `size` with N prerequisites made by `prerequisite` in
    /// one build, and room reserved for `nodes` nodes a call.
    fn new(
        size: Size,
        nodes: usize,
        mut prerequisite: impl FnMut(&mut BuildContext<Local>) -> P,
    ) -> Self {
        let mut graph = size.runtime();
        let prerequisites = graph.build(|b| (0..N).map(|_| prerequisite(b)).collect());
        graph.reserve_nodes(N * nodes);
        Calls {
            graph,
            prerequisites,
            made: Vec::with_capacity(N),
        }
    }

    /// The measured build: `call` on each prerequisite.
    fn run(&mut self, mut call: impl FnMut(&mut BuildContext<Local>, P) -> M) {
        let (prerequisites, made) = (&mut self.prerequisites, &mut self.made);
        self.graph.build(|b| {
            for p in prerequisites.drain(..) {
                made.push(call(b, p));
            }
        });
    }
}

/// An entrypoint's [`Entry`]: its node count, the prerequisite each call
/// consumes, and the call.
macro_rules! entry {
    (
        $(#[$doc:meta])*
        $name:ident, $nodes:expr,
        $p:ty => |$pb:ident| $prerequisite:expr,
        $m:ty => |$b:ident, $arg:pat_param| $call:expr $(,)?
    ) => {
        $(#[$doc])*
        pub struct $name(Calls<$p, $m>);

        impl Entry for $name {
            const NODES: usize = $nodes;

            fn setup(size: Size) -> Self {
                $name(Calls::new(size, Self::NODES, |$pb| $prerequisite))
            }

            fn run(&mut self) {
                self.0.run(|$b, $arg| $call);
            }

            fn runtime(&self) -> &Runtime {
                &self.0.graph
            }
        }
    };
}

entry!(
    /// `input`.
    Inputs, 1,
    () => |_b| (),
    (Stream<u64>, Input<u64>) => |b, ()| b.input::<u64>(),
);

entry!(
    /// `input_coalescing`.
    CoalescingInputs, 1,
    () => |_b| (),
    (Stream<u64>, Input<u64>) => |b, ()| b.input_coalescing(|x: u64, y| x.wrapping_add(y)),
);

entry!(
    /// `input_cell`: the input and the hold over it.
    InputCells, 2,
    () => |_b| (),
    (Cell<u64>, Input<u64>) => |b, ()| b.input_cell(0u64),
);

entry!(
    /// `input_cell_coalescing`: the input and the hold over it.
    CoalescingInputCells, 2,
    () => |_b| (),
    (Cell<u64>, Input<u64>) => |b, ()| b.input_cell_coalescing(0u64, |x: u64, y| x.wrapping_add(y)),
);

entry!(
    /// `constant`.
    Constants, 1,
    () => |_b| (),
    Cell<u64> => |b, ()| b.constant(0u64),
);

entry!(
    /// `never`.
    Nevers, 1,
    () => |_b| (),
    Stream<u64> => |b, ()| b.never::<u64>(),
);

entry!(
    /// `cell_loop` and its `close`, on a constant: the forward is a node of
    /// its own besides its definition.
    CellLoops, 1,
    Cell<u64> => |b| b.constant(0u64),
    Cell<u64> => |b, definition| {
        let (forward, closer): (Cell<u64>, CellLoop<u64>) = b.cell_loop();
        closer.close(b, definition);
        forward
    },
);

entry!(
    /// `state_loop` and its `close`, on an in-place accumulator's state:
    /// the forward is a node of its own besides its definition.
    StateLoops, 1,
    State<u64> => |b| b.never::<u64>().accumulate_mut(b, 0u64, |x, s: &mut u64| *s ^= x),
    State<u64> => |b, definition| {
        let (forward, closer): (State<u64>, StateLoop<u64>) = b.state_loop();
        closer.close(b, definition);
        forward
    },
);

entry!(
    /// `stream_loop` and its `close`, on an input's stream: the forward is
    /// the node the definition's chain is fused into.
    StreamLoops, 1,
    Stream<u64> => |b| b.input::<u64>().0,
    Stream<u64> => |b, definition| {
        let (forward, closer): (Stream<u64>, StreamLoop<u64>) = b.stream_loop();
        closer.close(b, definition);
        forward
    },
);

entry!(
    /// `share`, on a never: the chain node, with fan-out.
    Shares, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Shared<u64> => |b, s| s.share(b),
);

entry!(
    /// `node`, on a never: the chain node.
    Nodes, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Stream<u64> => |b, s| s.node(b),
);

entry!(
    /// `hold`, on a never.
    Holds, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Cell<u64> => |b, s| s.hold(b, 0u64),
);

entry!(
    /// `accumulate`, on a never.
    Accumulates, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Cell<u64> => |b, s| s.accumulate(b, 0u64, |x, s: &u64| s ^ x),
);

entry!(
    /// `accumulate_mut`, on a never.
    AccumulateMuts, 1,
    Stream<u64> => |b| b.never::<u64>(),
    State<u64> => |b, s| s.accumulate_mut(b, 0u64, |x, s: &mut u64| *s ^= x),
);

entry!(
    /// `scan`, on a never.
    Scans, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Stream<u64> => |b, s| s.scan(b, 0u64, |x, s: &u64| (x, s ^ x)),
);

entry!(
    /// `merge`, of two nevers.
    Merges, 1,
    [Stream<u64>; 2] => |b| [b.never::<u64>(), b.never::<u64>()],
    Stream<u64> => |b, [left, right]| left.merge(b, right, |x: u64, y| x.wrapping_add(y)),
);

entry!(
    /// `or_else`, of two nevers.
    OrElses, 1,
    [Stream<u64>; 2] => |b| [b.never::<u64>(), b.never::<u64>()],
    Stream<u64> => |b, [left, right]| left.or_else(b, right),
);

entry!(
    /// `unzip`, on a never of pairs: the node that keeps each pair, and one
    /// for each half.
    Unzips, 3,
    Stream<(u64, u64)> => |b| b.never::<(u64, u64)>(),
    (Stream<u64>, Stream<u64>) => |b, s| s.unzip(b),
);

entry!(
    /// `split`, on a never of vectors: the node that takes each vector, and
    /// the one that emits its elements.
    Splits, 2,
    Stream<Vec<u64>> => |b| b.never::<Vec<u64>>(),
    Stream<u64> => |b, s| s.split(b),
);

entry!(
    /// `defer`, on a never: the node that takes each event, and the one
    /// that emits it.
    Defers, 2,
    Stream<u64> => |b| b.never::<u64>(),
    Stream<u64> => |b, s| s.defer(b),
);

entry!(
    /// `construct`, on a never: the node, without its closure ever running.
    Constructs, 1,
    Stream<u64> => |b| b.never::<u64>(),
    Stream<u64> => |b, s| s.construct(b, |_, x: u64| x),
);

/// A cell for a call to consume: a hold over a never.
fn cell(b: &mut BuildContext<Local>) -> Cell<u64> {
    b.never::<u64>().hold(b, 0u64)
}

/// A state for a call to consume: an in-place accumulator's, over a never.
fn state(b: &mut BuildContext<Local>) -> State<u64> {
    b.never::<u64>()
        .accumulate_mut(b, 0u64, |x, s: &mut u64| *s ^= x)
}

entry!(
    /// `map_cell` on a `Cell`.
    MapCells, 1,
    Cell<u64> => |b| cell(b),
    Cell<u64> => |b, c| c.map_cell(b, |x: &u64| x ^ 1),
);

entry!(
    /// `map_cell` on a `State`.
    MapStates, 1,
    State<u64> => |b| state(b),
    State<u64> => |b, s| s.map_cell(b, |x: &u64| x ^ 1),
);

entry!(
    /// `lift` of two cells.
    Lift2s, 1,
    [Cell<u64>; 2] => |b| [cell(b), cell(b)],
    Cell<u64> => |b, [c0, c1]| (c0, c1).lift(b, |x: &u64, y: &u64| x ^ y),
);

entry!(
    /// `lift` of six cells.
    Lift6s, 1,
    [Cell<u64>; 6] => |b| [cell(b), cell(b), cell(b), cell(b), cell(b), cell(b)],
    Cell<u64> => |b, [c0, c1, c2, c3, c4, c5]| (c0, c1, c2, c3, c4, c5)
        .lift(b, |a: &u64, b: &u64, c: &u64, d: &u64, e: &u64, f: &u64| a ^ b ^ c ^ d ^ e ^ f),
);

entry!(
    /// `steps`.
    Steps, 1,
    Cell<u64> => |b| cell(b),
    Stream<u64> => |b, c| c.steps(b),
);

entry!(
    /// `steps_with_current`.
    StepsWithCurrents, 1,
    Cell<u64> => |b| cell(b),
    Stream<u64> => |b, c| c.steps_with_current(b),
);

entry!(
    /// `calm`: its steps, and the hold of the ones that changed.
    Calms, 2,
    Cell<u64> => |b| cell(b),
    Cell<u64> => |b, c| c.calm(b),
);

entry!(
    /// `switch_cell` on a cell of cells; each outer allows one switch.
    SwitchCells, 1,
    Cell<Cell<u64>> => |b| {
        let inner = cell(b);
        b.never::<Cell<u64>>().hold(b, inner)
    },
    Cell<u64> => |b, outer| outer.switch_cell(b),
);

entry!(
    /// `switch_cell` on a cell of states; each outer allows one switch.
    SwitchStates, 1,
    Cell<State<u64>> => |b| {
        let inner = state(b);
        b.never::<State<u64>>().hold(b, inner)
    },
    State<u64> => |b, outer| outer.switch_cell(b),
);

entry!(
    /// `switch_stream` on a cell of streams; each outer allows one switch.
    SwitchStreams, 1,
    Cell<Stream<u64>> => |b| {
        let inner = b.never::<u64>();
        b.never::<Stream<u64>>().hold(b, inner)
    },
    Stream<u64> => |b, outer| outer.switch_stream(b),
);

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry's build makes the nodes it claims, at every size, and
    /// doesn't grow the arena: its setup reserved enough.
    fn makes_its_nodes<E: Entry>() {
        for size in [Size::Empty, Size::Frame] {
            let mut entry = E::setup(size);
            let live = entry.runtime().live_nodes();
            let capacity = entry.runtime().arena_capacity();
            entry.run();
            assert_eq!(
                entry.runtime().live_nodes(),
                live + N * E::NODES,
                "{size:?}: the build made the wrong number of nodes"
            );
            assert_eq!(
                entry.runtime().arena_capacity(),
                capacity,
                "{size:?}: the build grew the arena"
            );
        }
    }

    #[test]
    fn inputs_make_their_nodes() {
        makes_its_nodes::<Inputs>();
    }

    #[test]
    fn coalescing_inputs_make_their_nodes() {
        makes_its_nodes::<CoalescingInputs>();
    }

    #[test]
    fn input_cells_make_their_nodes() {
        makes_its_nodes::<InputCells>();
    }

    #[test]
    fn coalescing_input_cells_make_their_nodes() {
        makes_its_nodes::<CoalescingInputCells>();
    }

    #[test]
    fn constants_make_their_nodes() {
        makes_its_nodes::<Constants>();
    }

    #[test]
    fn nevers_make_their_nodes() {
        makes_its_nodes::<Nevers>();
    }

    #[test]
    fn cell_loops_make_their_nodes() {
        makes_its_nodes::<CellLoops>();
    }

    #[test]
    fn state_loops_make_their_nodes() {
        makes_its_nodes::<StateLoops>();
    }

    #[test]
    fn stream_loops_make_their_nodes() {
        makes_its_nodes::<StreamLoops>();
    }

    #[test]
    fn shares_make_their_nodes() {
        makes_its_nodes::<Shares>();
    }

    #[test]
    fn nodes_make_their_nodes() {
        makes_its_nodes::<Nodes>();
    }

    #[test]
    fn holds_make_their_nodes() {
        makes_its_nodes::<Holds>();
    }

    #[test]
    fn accumulates_make_their_nodes() {
        makes_its_nodes::<Accumulates>();
    }

    #[test]
    fn accumulate_muts_make_their_nodes() {
        makes_its_nodes::<AccumulateMuts>();
    }

    #[test]
    fn scans_make_their_nodes() {
        makes_its_nodes::<Scans>();
    }

    #[test]
    fn merges_make_their_nodes() {
        makes_its_nodes::<Merges>();
    }

    #[test]
    fn or_elses_make_their_nodes() {
        makes_its_nodes::<OrElses>();
    }

    #[test]
    fn unzips_make_their_nodes() {
        makes_its_nodes::<Unzips>();
    }

    #[test]
    fn splits_make_their_nodes() {
        makes_its_nodes::<Splits>();
    }

    #[test]
    fn defers_make_their_nodes() {
        makes_its_nodes::<Defers>();
    }

    #[test]
    fn constructs_make_their_nodes() {
        makes_its_nodes::<Constructs>();
    }

    #[test]
    fn map_cells_make_their_nodes() {
        makes_its_nodes::<MapCells>();
    }

    #[test]
    fn map_states_make_their_nodes() {
        makes_its_nodes::<MapStates>();
    }

    #[test]
    fn lift2s_make_their_nodes() {
        makes_its_nodes::<Lift2s>();
    }

    #[test]
    fn lift6s_make_their_nodes() {
        makes_its_nodes::<Lift6s>();
    }

    #[test]
    fn steps_make_their_nodes() {
        makes_its_nodes::<Steps>();
    }

    #[test]
    fn steps_with_currents_make_their_nodes() {
        makes_its_nodes::<StepsWithCurrents>();
    }

    #[test]
    fn calms_make_their_nodes() {
        makes_its_nodes::<Calms>();
    }

    #[test]
    fn switch_cells_make_their_nodes() {
        makes_its_nodes::<SwitchCells>();
    }

    #[test]
    fn switch_states_make_their_nodes() {
        makes_its_nodes::<SwitchStates>();
    }

    #[test]
    fn switch_streams_make_their_nodes() {
        makes_its_nodes::<SwitchStreams>();
    }
}
