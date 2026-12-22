#![forbid(unsafe_code)]

#[path = "../scale_fill.rs"]
mod scale_fill;

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};

// `scale-stage fill <file>` without the allocator that counts every allocation, so its times
// are the ones of the app.
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (file, way, limit) = match args.as_slice() {
        [file, way] => (file, way, None),
        [file, way, "--rows", rows] => (file, way, Some(rows.parse().context("rows")?)),
        _ => bail!("usage: measure_fill_file <file.xlsx> <down|handle|enter|paste> [--rows <n>]"),
    };
    let way = scale_fill::Way::parse(way)?;
    scale_fill::run(Path::new(file), way, limit, &mut |name, step| {
        println!("stage={name} begin");
        let start = Instant::now();
        let extra = step()?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("stage={name} ms={ms:.1} {extra}");
        Ok(())
    })
}
