//! Draws a scene written as JSON, to look at it and to time it:
//! `cargo run -p denkocut-motion --example scene -- <scene.json> <folder> [look] [w h] [seconds]`.
//! Writes a still each half second, then draws every frame and prints how
//! long a frame took and what the checks say.

use std::path::PathBuf;
use std::time::Instant;

use denkocut_motion::{Graphic, Look, Place, Renderer, Scene};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scene: Scene = serde_json::from_str(&std::fs::read_to_string(
        args.first().ok_or("give a scene's JSON file")?,
    )?)?;
    let dir = PathBuf::from(args.get(1).ok_or("give a folder to write to")?);
    let look = args.get(2).map_or("editorial", |a| a.as_str());
    let width: u32 = args.get(3).map_or(Ok(1920), |a| a.parse())?;
    let height: u32 = args.get(4).map_or(Ok(1080), |a| a.parse())?;
    let seconds: f64 = args.get(5).map_or(Ok(4.0), |a| a.parse())?;
    std::fs::create_dir_all(&dir)?;
    let g = Graphic {
        scene,
        look: Look::built_in(look).ok_or("no such look")?,
        width,
        height,
        fps: 30,
        place: Place::Usual,
        seconds,
        cut: None,
    };
    let mut r = Renderer::new();
    for half in 0..(seconds * 2.0) as u32 {
        let ms = half * 500 + 250;
        let f = r.frame(&g, ms as f64 / 1000.0, 1.0)?;
        std::fs::write(
            dir.join(format!("{look}-{width}x{height}-{ms:05}.png")),
            f.png()?,
        )?;
    }
    let started = Instant::now();
    let checks = r.render(&g, 1.0, |_| Ok(()))?;
    let took = started.elapsed().as_secs_f64();
    println!(
        "{} frames in {took:.2} s: {:.1} ms a frame, all threads together",
        g.frames(),
        took * 1000.0 / g.frames() as f64
    );
    let held = g.shown() as f64 / 30.0;
    let started = Instant::now();
    r.frame(&g, held, 1.0)?;
    let built = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    r.frame(&g, held, 1.0)?;
    println!(
        "one held frame on one thread: {:.1} ms, {built:.1} ms with building the graphic first",
        started.elapsed().as_secs_f64() * 1000.0
    );
    for c in checks {
        println!(
            "{} {}: {}",
            if c.passed { "ok  " } else { "FAIL" },
            c.name,
            c.detail
        );
    }
    Ok(())
}
