use stackrinse_core::recovery::reconcile;
use std::io::Write;
include!("../../src/managed/fixture.rs");

#[path = "generated_cases.rs"]
mod cases;
