//! Instruction-count benchmarks, run in CI as the regression gate.
//!
//! CI runs this twice in one job, first on the base commit and then on the
//! head commit, so the second run is compared against the first. A regression
//! beyond the configured limit fails the run, after every benchmark has been
//! compared. For now CI reports that failure without blocking the pull
//! request; see the regression job in `ci.yml`.

mod build_benches;
mod shapes_benches;

use gungraun::{Callgrind, EventKind, LibraryBenchmarkConfig, main};

use build_benches::build;
use shapes_benches::shapes;

main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::default().soft_limits([(EventKind::Ir, 5.0)]));
    library_benchmark_groups = shapes, build
);
