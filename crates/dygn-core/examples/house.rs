//! Prints the example house's year: `cargo run --release -p dygn-core --example house`.

use std::time::Instant;

use dygn_core::climate::Climate;
use dygn_core::compliance::{Level, check};
use dygn_core::library::example_house;
use dygn_core::results::calculate;

#[expect(clippy::print_stdout, reason = "an example reports on stdout")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let project = example_house();
    let climate = Climate::from_library("goteborg")?;
    let started = Instant::now();
    let results = calculate(&project, &climate)?;
    let one_year = started.elapsed();
    let rules = check(&project, &climate, Level::NewNearlyZeroEnergy)?;
    println!(
        "one year takes {one_year:?}, with the rules {:?}",
        started.elapsed()
    );
    println!("{:#?}\n{:?}", results.year, results.bought);
    println!(
        "E-tal {:.1?}\nUm {:.3?}\nPel {:.1?}\ntime constant {:.0} h, design temperature {} C",
        rules.energy_performance,
        rules.mean_u,
        rules.electric_power,
        rules.time_constant_h,
        rules.design_temperature_c
    );
    Ok(())
}
