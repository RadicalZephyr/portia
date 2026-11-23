//! What the build benchmarks measure: one build of [`N`] calls to one
//! node-creating entrypoint, into a graph of a given [`Size`].
//!
//! Each entrypoint is an [`Entry`]. Its setup builds whatever its calls
//! consume, N of each since streams are affine, and reserves room for the
//! nodes the calls make; its run is the measured build. The reasons are in
//! the regression bench's `build_benches` module.

use portia::{Builder, CollectionPolicy, Input, Runtime, Stream};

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

/// The runtime an entry's setup starts from: `size`, with room for its
/// calls' nodes.
fn reserved<E: Entry>(size: Size) -> Runtime {
    let mut graph = size.runtime();
    graph.reserve_nodes(N * E::NODES);
    graph
}

/// `input`: N inputs, kept so the build drops nothing.
pub struct Inputs {
    graph: Runtime,
    made: Vec<(Stream<u64>, Input<u64>)>,
}

impl Entry for Inputs {
    const NODES: usize = 1;

    fn setup(size: Size) -> Self {
        Inputs {
            graph: reserved::<Self>(size),
            made: Vec::with_capacity(N),
        }
    }

    fn run(&mut self) {
        let made = &mut self.made;
        self.graph.build(|b| {
            for _ in 0..N {
                made.push(b.input::<u64>());
            }
        });
    }

    fn runtime(&self) -> &Runtime {
        &self.graph
    }
}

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
}
