// SPDX-License-Identifier: AGPL-3.0-only
//! `cargo run -p denkocut-motion --example stills -- <folder> [w h]`.
//! FFmpeg lays a still over a picture:
//! `ffmpeg -i shot.png -i file.png -filter_complex overlay out.png`.

use std::path::PathBuf;

use denkocut_motion::{Bar, Graphic, Look, Place, Renderer, Scene, LOOKS};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(args.first().ok_or("give a folder to write to")?);
    let width: u32 = args.get(1).map_or(Ok(1920), |a| a.parse())?;
    let height: u32 = args.get(2).map_or(Ok(1080), |a| a.parse())?;
    std::fs::create_dir_all(&dir)?;
    let scenes = [
        (
            "stat",
            Scene::Stat {
                value: "40%".into(),
                label: "growth in a year".into(),
            },
        ),
        (
            "title",
            Scene::Title {
                title: "Editing is the product".into(),
                kicker: "Chapter two".into(),
                icon: String::new(),
            },
        ),
        (
            "title-icon",
            Scene::Title {
                title: "Your footage stays on your laptop".into(),
                kicker: "Private by default".into(),
                icon: "lock".into(),
            },
        ),
        (
            "list-icons",
            Scene::List {
                items: vec![
                    "Record one take".into(),
                    "Write the brief".into(),
                    "Approve the cut".into(),
                ],
                title: "Three steps".into(),
                icons: vec!["video".into(), "pencil".into(), "check".into()],
                beats: Vec::new(),
            },
        ),
        (
            "flow",
            Scene::Flow {
                steps: vec![
                    "Your clips".into(),
                    "Transcript".into(),
                    "Finished video".into(),
                ],
                icons: vec!["folder".into(), "text".into(), "film".into()],
                title: "How it works".into(),
                beats: Vec::new(),
            },
        ),
        (
            "flow-numbers",
            Scene::Flow {
                steps: vec!["Upload".into(), "Review once".into()],
                icons: Vec::new(),
                title: String::new(),
                beats: Vec::new(),
            },
        ),
        (
            "compare",
            Scene::Compare {
                before: "Three days in the editor".into(),
                after: "Ten minutes".into(),
                labels: [String::new(), String::new()],
                icons: vec!["hourglass".into(), "lightning".into()],
                beats: Vec::new(),
            },
        ),
        (
            "chart",
            Scene::Chart {
                bars: vec![
                    Bar {
                        label: "2023".into(),
                        value: "12k".into(),
                    },
                    Bar {
                        label: "2024".into(),
                        value: "31k".into(),
                    },
                    Bar {
                        label: "2025".into(),
                        value: "85k".into(),
                    },
                ],
                title: "Monthly viewers".into(),
                beats: Vec::new(),
            },
        ),
        (
            "lower",
            Scene::Lower {
                name: "Ada Okafor".into(),
                role: "Founder, Northwind Labs".into(),
            },
        ),
        (
            "quote",
            Scene::Quote {
                quote: "Make the cut feel like it was always there.".into(),
                who: "An editor".into(),
            },
        ),
    ];
    let mut r = Renderer::new();
    for (name, scene) in &scenes {
        for look in LOOKS {
            let g = Graphic {
                scene: scene.clone(),
                look: Look::built_in(look).ok_or("no such look")?,
                width,
                height,
                fps: 30,
                place: Place::Usual,
                seconds: 4.0,
                cut: None,
            };
            for ms in [300u32, 1200, 3000] {
                let f = r.frame(&g, ms as f64 / 1000.0, 1.0)?;
                std::fs::write(
                    dir.join(format!("{name}-{look}-{width}x{height}-{ms}.png")),
                    f.png()?,
                )?;
            }
        }
    }
    Ok(())
}
