//! What building costs: a benchmark for each entrypoint that creates a
//! node, and for the fixed costs of a runtime and a build.
//!
//! Each entrypoint's benchmark is one build of `N` calls to it, into a
//! fresh runtime (`empty`) and into the frame shape's 10,002 nodes
//! (`frame`), so that a cost that grows with the graph shows. Setup builds
//! what the calls consume, N of each since streams are affine, outside
//! what is counted, and the body hands the runtime back, so its drop isn't
//! counted either. Collection is manual, since a collection that falls due
//! after a build would land in the count or not depending on how much
//! everything else allocated.
//!
//! Every setup reserves the arena for the nodes its build makes. A build
//! that crosses one of the arena's doublings moves every node already
//! there, up to twice the instructions of the same build with room (RFD 3,
//! and the arena-growth probe in the research notes). That is far
//! past the gate's 5%, and whether a build crosses depends on every other
//! node in the graph, so without the reservation a change to any
//! entrypoint's node count could move every other entrypoint's benchmark.
//! Reserved, an entrypoint's count moves only when the entrypoint does.
//! We considered building on reused slots instead, freed by a collection
//! in setup, which needs no API; but a fresh graph doesn't build on reused
//! slots, so every entrypoint would be measured on a path the first build
//! never takes.
//!
//! What growth costs isn't measured here. Most of it is the kernel
//! remapping the arena's blocks and faulting in their pages, which
//! callgrind doesn't count, so an instruction count sees a fraction of it,
//! and a smaller fraction the larger the graph. It is a wall-clock
//! question, for the shapes benches run by hand.
//!
//! `portia_bench::build`'s tests check that each benchmark's build makes
//! the nodes it claims, at both sizes, and doesn't grow the arena.
//!
//! # When a count moves
//!
//! A count here can move when nothing its benchmark runs has changed. The
//! bench profile's fat LTO and single codegen unit take away one cause,
//! how rustc splits a crate into units, but LLVM's inlining still depends
//! on the whole program. The main remaining cause is how many places call
//! a function: one with a single caller is usually inlined into it, and
//! one with several often isn't. Callers include every instantiation of a
//! generic, so a new benchmark that calls `never::<Vec<u64>>` gives
//! `Builder::make::<DefaultNode>` a second caller and moves `never`'s own
//! benchmark, by about 12% when that happened. No boundary in the
//! benchmark helps: the inlining that moves is inside portia.
//!
//! So a moved count is something to explain before it's a regression.
//! Gungraun keeps each benchmark's callgrind output under
//! `target/gungraun`, with one file per saved baseline, and
//! `callgrind_annotate` on the old and new files lists the cost of each
//! function. A function that appears in one list and not the other is
//! usually the answer: it was inlined in one build and not in the other.
//!
//! # Coverage
//!
//! Every entrypoint that creates a node, and the benchmark that measures
//! it; `-` is none yet. A new entrypoint joins this list with its
//! benchmark.
//!
//! On `Local`, each entrypoint:
//!
//! - `input`: `input`
//! - `input_coalescing`: `input_coalescing`
//! - `input_cell`: `input_cell`
//! - `input_cell_coalescing`: `input_cell_coalescing`
//! - `constant`: `constant`
//! - `never`: `never`
//! - `cell_loop` and its `close`: `cell_loop`
//! - `state_loop` and its `close`: `state_loop`
//! - `stream_loop` and its `close`: `stream_loop`
//! - `share`: `share`
//! - `node`: `node`
//! - `hold`: `hold`
//! - `accumulate`: `accumulate`
//! - `accumulate_mut`: `accumulate_mut`
//! - `scan`: `scan`
//! - `merge`: `merge`
//! - `or_else`: `or_else`
//! - `unzip`: `unzip`
//! - `split`: `split`
//! - `defer`: `defer`
//! - `construct`: `construct`
//! - `map_cell`, on a `Cell` and on a `State`: `map_cell`, `map_cell_state`
//! - `lift`, from two to six cells: `lift2` and `lift6`, the two ends
//! - `steps`: `steps`
//! - `steps_with_current`: `steps_with_current`
//! - `calm`: `calm`
//! - `switch_cell`, on a `Cell` and on a `State`: `switch_cell`, `switch_cell_state`
//! - `switch_stream`: `switch_stream`
//!
//! On `Threaded`, through `Portable`, and inside a `construct` at
//! transaction time, one entrypoint for each builder primitive, since the
//! entrypoints share the primitives' code there:
//!
//! - `make`: -
//! - `make_pair`: -
//! - `make_switch_cell`: -
//! - `make_switch_stream`: -
//! - `make_construct`: -
//! - `open_forward`: -
//! - `close_cell`: -
//! - `close_stream`: -
//!
//! The fixed costs: `Runtime::local`, `runtime_local`; an empty `build`,
//! `empty_build`; an empty `build_anchored`, `empty_build_anchored`.

use gungraun::{library_benchmark, library_benchmark_group};
use std::hint::black_box;

use portia::{Anchored, Local, Runtime};
use portia_bench::build::{
    AccumulateMuts, Accumulates, Calms, CellLoops, CoalescingInputCells, CoalescingInputs,
    Constants, Constructs, Defers, Entry, Holds, InputCells, Inputs, Lift2s, Lift6s, MapCells,
    MapStates, Merges, Nevers, Nodes, OrElses, Scans, Shares, Size, Splits, StateLoops, Steps,
    StepsWithCurrents, StreamLoops, SwitchCells, SwitchStates, SwitchStreams, Unzips,
};

#[library_benchmark]
fn runtime_local() -> Runtime {
    Runtime::local()
}

#[library_benchmark]
#[bench::empty(args = (Size::Empty), setup = Size::runtime)]
#[bench::frame(args = (Size::Frame), setup = Size::runtime)]
fn empty_build(mut graph: Runtime) -> Runtime {
    graph.build(|_| ());
    graph
}

#[library_benchmark]
#[bench::empty(args = (Size::Empty), setup = Size::runtime)]
#[bench::frame(args = (Size::Frame), setup = Size::runtime)]
fn empty_build_anchored(mut graph: Runtime) -> (Runtime, Anchored<()>) {
    let anchored = graph.build_anchored(|_| ());
    (graph, anchored)
}

/// A benchmark of one entry at both sizes, named for its entrypoint.
///
/// The setup is named through `self::`: from gungraun 0.20, `#[bench]` can't
/// resolve a setup that arrives as a bare `macro_rules!` argument, and a path
/// through `self::` resolves.
macro_rules! entry_bench {
    ($name:ident, $entry:ident) => {
        #[library_benchmark]
        #[bench::empty(args = (Size::Empty), setup = self::$entry::<Local>::setup)]
        #[bench::frame(args = (Size::Frame), setup = self::$entry::<Local>::setup)]
        fn $name(mut entry: $entry<Local>) -> $entry<Local> {
            entry.run();
            black_box(entry)
        }
    };
}

entry_bench!(input, Inputs);
entry_bench!(input_coalescing, CoalescingInputs);
entry_bench!(input_cell, InputCells);
entry_bench!(input_cell_coalescing, CoalescingInputCells);
entry_bench!(constant, Constants);
entry_bench!(never, Nevers);
entry_bench!(cell_loop, CellLoops);
entry_bench!(state_loop, StateLoops);
entry_bench!(stream_loop, StreamLoops);
entry_bench!(share, Shares);
entry_bench!(node, Nodes);
entry_bench!(hold, Holds);
entry_bench!(accumulate, Accumulates);
entry_bench!(accumulate_mut, AccumulateMuts);
entry_bench!(scan, Scans);
entry_bench!(merge, Merges);
entry_bench!(or_else, OrElses);
entry_bench!(unzip, Unzips);
entry_bench!(split, Splits);
entry_bench!(defer, Defers);
entry_bench!(construct, Constructs);
entry_bench!(map_cell, MapCells);
entry_bench!(map_cell_state, MapStates);
entry_bench!(lift2, Lift2s);
entry_bench!(lift6, Lift6s);
entry_bench!(steps, Steps);
entry_bench!(steps_with_current, StepsWithCurrents);
entry_bench!(calm, Calms);
entry_bench!(switch_cell, SwitchCells);
entry_bench!(switch_cell_state, SwitchStates);
entry_bench!(switch_stream, SwitchStreams);

library_benchmark_group!(
    name = build;
    benchmarks =
        runtime_local, empty_build, empty_build_anchored,
        input, input_coalescing, input_cell, input_cell_coalescing, constant, never,
        cell_loop, state_loop, stream_loop,
        share, node, hold, accumulate, accumulate_mut, scan, merge, or_else, unzip, split, defer,
        construct,
        map_cell, map_cell_state, lift2, lift6, steps, steps_with_current, calm,
        switch_cell, switch_cell_state, switch_stream
);
