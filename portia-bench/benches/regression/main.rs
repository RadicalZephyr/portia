//! Instruction-count benchmarks, run in CI as the regression gate.
//!
//! CI runs this twice in one job, first on the base commit and then on the
//! head commit, so the second run is compared against the first and fails on a
//! regression beyond the configured limit.

mod build_benches;
mod shapes_benches;

use gungraun::{Callgrind, EventKind, LibraryBenchmarkConfig, main};

use build_benches::build;
use shapes_benches::shapes;

main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::default().soft_limits([(EventKind::Ir, 5.0)]).fail_fast(true));
    library_benchmark_groups = shapes, build
);
