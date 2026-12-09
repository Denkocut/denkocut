// SPDX-License-Identifier: AGPL-3.0-only
//! The transform: the picture (already scaled to the frame) has its crop
//! blanked, gets a 2-pixel border, and `perspective` sends its four
//! corners where the position, size and turn put them; the border keeps
//! what's outside the picture black (main video) or transparent (placed
//! items). Keyframes become expressions of time, evaluated per frame.
//! Opacity fades the main video to black, or a placed picture's alpha.

use crate::model::{MediaKind, TimelineSegment};
use crate::piece::{base_of, property_keys, ramp_steps, Effects};
use crate::render::atempo;

fn is_normal(speed: f64) -> bool {
    (speed - 1.0).abs() < 1e-9
}

fn slow(fx: &Effects, speed: f64) -> bool {
    match fx.ramp() {
        Some((from, to)) => from < 1.0 || to < 1.0,
        None => speed < 1.0,
    }
}

/// How frames go back onto the output grid after a speed change: dropped
/// or repeated, or made in between (smooth slow motion).
fn frame_step(fx: &Effects, speed: f64, fps: u32) -> String {
    if fx.playback.smooth && slow(fx, speed) {
        format!("minterpolate=fps={fps}:mi_mode=mci")
    } else {
        format!("fps={fps}")
    }
}

/// The picture of piece `s` (copy `j` of source `n`) up to its look, when
/// it's a freeze frame or plays backwards, ramped or smooth. `pre` and
/// `post` are the seconds of footage past its ends a dissolve uses.
/// `None` for any other piece: it keeps its usual trim.
pub(crate) fn piece_picture(
    s: &TimelineSegment,
    fx: &Effects,
    (n, j): (usize, usize),
    fps: u32,
    (pre, post): (f64, f64),
) -> Option<String> {
    let d = s.out_len();
    let frame = 1.0 / fps as f64;
    if s.freeze {
        return Some(format!(
            "[v{n}_{j}]trim=start={:.4}:end={:.4},setpts=PTS-STARTPTS,fps={fps},tpad=stop_mode=clone:stop_duration={:.4},trim=duration={d:.4},setpts=PTS-STARTPTS",
            s.src_start - frame / 4.0,
            s.src_start + frame * 0.75,
            d + frame
        ));
    }
    let ramp = fx.ramp();
    let smooth = fx.playback.smooth && slow(fx, s.speed);
    if !fx.playback.reverse && ramp.is_none() && !smooth {
        return None;
    }
    let mut chain = format!(
        "[v{n}_{j}]trim=start={:.4}:end={:.4},setpts=PTS-STARTPTS",
        s.src_start - pre * s.speed,
        s.src_end + post * s.speed
    );
    if fx.playback.reverse {
        chain.push_str(",reverse");
    }
    let step = frame_step(fx, s.speed, fps);
    match ramp {
        Some((from, to)) => chain.push_str(&format!(
            ",setpts='({})/TB',{step}",
            ramp_time(s, from, to, pre)
        )),
        None if !is_normal(s.speed) => {
            chain.push_str(&format!(",setpts=PTS/{:.6},{step}", s.speed))
        }
        // Back on the frame grid with a known rate, so later padding works.
        None => chain.push_str(&format!(",{step}")),
    }
    Some(chain)
}

/// The output time (seconds) of input time T of a ramped piece: each step
/// covers an equal stretch of footage at its own speed, scaled so the
/// piece fills exactly its length on the frame grid. Footage before the
/// first step (a dissolve's) plays at the first speed, after the last at
/// the last.
fn ramp_time(s: &TimelineSegment, from: f64, to: f64, pre: f64) -> String {
    let speeds = ramp_steps(from, to);
    let n = speeds.len();
    let step_src = (s.src_end - s.src_start) / n as f64;
    let raw: f64 = speeds.iter().map(|v| step_src / v).sum();
    let c = if raw > 0.0 { s.out_len() / raw } else { 1.0 };
    let pre_src = pre * s.speed;
    let mut starts = Vec::new();
    let mut out = pre;
    for v in &speeds {
        starts.push(out);
        out += c * step_src / v;
    }
    let branch = |k: usize| {
        format!(
            "{:.6}+(T-{:.6})*{:.6}",
            starts[k],
            pre_src + k as f64 * step_src,
            c / speeds[k]
        )
    };
    let mut e = branch(n - 1);
    for k in (0..n - 1).rev() {
        e = format!(
            "if(lt(T,{:.6}),{},{e})",
            pre_src + (k + 1) as f64 * step_src,
            branch(k)
        );
    }
    e
}

/// Sound at another speed: tempo changed with the pitch kept, or played
/// faster or slower like a tape.
fn tempo(speed: f64, keep_pitch: bool) -> String {
    if keep_pitch {
        atempo(speed)
    } else {
        format!(
            "asetrate={},aresample=48000",
            (48000.0 * speed).round() as i64
        )
    }
}

/// The sound of piece `i` (copy `j` of source `n`) up to its volume, when
/// it's a freeze frame (silence) or plays backwards, ramped or with its
/// pitch following its speed. `None` for any other piece: it keeps its
/// usual trim and tempo.
pub(crate) fn piece_sound(
    s: &TimelineSegment,
    i: usize,
    fx: &Effects,
    (n, j): (usize, usize),
    (pre, post): (f64, f64),
) -> Option<String> {
    let d = s.out_len() + pre + post;
    if s.freeze {
        // Silence made from its own copy of the sound, so every copy is
        // used (a copy sent to `anullsink` can stall FFmpeg).
        return Some(format!(
            "[a{n}_{j}]atrim=start={:.4}:duration={d:.4},asetpts=PTS-STARTPTS,volume=0,apad,atrim=end={d:.4}",
            s.src_start
        ));
    }
    let ramp = fx.ramp();
    let pitch = !fx.playback.keep_pitch && !is_normal(s.speed);
    if !fx.playback.reverse && ramp.is_none() && !pitch {
        return None;
    }
    let (from, to) = (s.src_start - pre * s.speed, s.src_end + post * s.speed);
    let mut chain = format!("[a{n}_{j}]atrim=start={from:.4}:end={to:.4},asetpts=PTS-STARTPTS");
    if fx.playback.reverse {
        chain.push_str(",areverse");
    }
    match ramp {
        Some((from, to)) => {
            let speeds = ramp_steps(from, to);
            let k = speeds.len();
            let step_src = (to - from) / k as f64;
            let raw: f64 = speeds.iter().map(|v| step_src / v).sum();
            let c = if raw > 0.0 { d / raw } else { 1.0 };
            let outs: String = (0..k).map(|x| format!("[rp{i}_{x}]")).collect();
            chain.push_str(&format!("[rp{i}];\n[rp{i}]asplit={k}{outs};\n"));
            for (x, v) in speeds.iter().enumerate() {
                let end = if x + 1 == k {
                    String::new()
                } else {
                    format!(":end={:.6}", (x + 1) as f64 * step_src)
                };
                chain.push_str(&format!(
                    "[rp{i}_{x}]atrim=start={:.6}{end},asetpts=PTS-STARTPTS,{}[rq{i}_{x}];\n",
                    x as f64 * step_src,
                    tempo(v / c, fx.playback.keep_pitch)
                ));
            }
            let ins: String = (0..k).map(|x| format!("[rq{i}_{x}]")).collect();
            chain.push_str(&format!("{ins}concat=n={k}:v=0:a=1"));
            chain.push_str(&format!(",apad,atrim=end={d:.4}"));
        }
        None if !is_normal(s.speed) => chain.push_str(&format!(
            ",{},apad,atrim=end={d:.4}",
            tempo(s.speed, fx.playback.keep_pitch)
        )),
        None => {}
    }
    Some(chain)
}

pub(crate) fn gain(fx: &Effects) -> String {
    if fx.gain_db == 0.0 {
        String::new()
    } else {
        format!(",volume={:.2}dB", fx.gain_db)
    }
}

/// A property as an expression of the time `tv` (seconds into the piece):
/// its value, or a line through its keyframes held before the first and
/// after the last.
fn animated(fx: &Effects, name: &str, tv: &str) -> (String, bool) {
    let keys = property_keys(fx, name);
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return (format!("{:.6}", base_of(&fx.transform, name)), false);
    };
    let mut e = format!("{:.6}", last.1);
    for w in keys.windows(2).rev() {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        let line = if t1 - t0 <= 0.0 {
            format!("{v1:.6}")
        } else {
            format!("{v0:.6}+({:.6})*({tv}-{t0:.6})", (v1 - v0) / (t1 - t0))
        };
        e = format!("if(lt({tv},{t1:.6}),{line},{e})");
    }
    (
        format!("if(lt({tv},{:.6}),{:.6},{e})", first.0, first.1),
        true,
    )
}

/// The transform of a piece or placed picture, as filters to append to its
/// chain; empty when it has none. `on_black`: the main video, flattened on
/// black; otherwise a placed picture, transparent around it. Keyframe times
/// count from `pre` seconds into the chain (main video) or from `base`
/// seconds of the output (a placed item, whose frames are stamped with
/// their output time).
pub(crate) fn look(fx: &Effects, fps: u32, pre: f64, base: f64, on_black: bool) -> String {
    if !fx.has_look() {
        return String::new();
    }
    let t = &fx.transform;
    let mut out = String::new();
    let (black, extra) = if on_black {
        ("black", "")
    } else {
        ("black@0", ":replace=1")
    };
    let crop = &t.crop;
    for (on, x, y, w, h) in [
        (
            crop.left,
            "0".to_string(),
            "0".to_string(),
            format!("iw*{:.6}", crop.left / 100.0),
            "ih".to_string(),
        ),
        (
            crop.right,
            format!("iw*{:.6}", 1.0 - crop.right / 100.0),
            "0".to_string(),
            format!("iw*{:.6}", crop.right / 100.0),
            "ih".to_string(),
        ),
        (
            crop.top,
            "0".to_string(),
            "0".to_string(),
            "iw".to_string(),
            format!("ih*{:.6}", crop.top / 100.0),
        ),
        (
            crop.bottom,
            "0".to_string(),
            format!("ih*{:.6}", 1.0 - crop.bottom / 100.0),
            "iw".to_string(),
            format!("ih*{:.6}", crop.bottom / 100.0),
        ),
    ] {
        if on > 0.0 {
            out.push_str(&format!(
                ",drawbox=x={x}:y={y}:w={w}:h={h}:color={black}:t=fill{extra}"
            ));
        }
    }

    let frames = format!("(in/{fps}-{pre:.6})");
    let (x, kx) = animated(fx, "x", &frames);
    let (y, ky) = animated(fx, "y", &frames);
    let (scale, ks) = animated(fx, "scale", &frames);
    let (rotation, kr) = animated(fx, "rotation", &frames);
    let moved = t.x != 0.0 || t.y != 0.0 || t.scale != 100.0 || t.rotation != 0.0;
    if moved || kx || ky || ks || kr {
        let vars = format!("st(0,({scale})/100);st(1,({rotation})*PI/180);st(2,{x});st(3,{y});");
        let mut corners = Vec::new();
        for (k, (sx, sy)) in [(-1, -1), (1, -1), (-1, 1), (1, 1)].iter().enumerate() {
            corners.push(format!(
                "x{k}='{vars}W/2+ld(0)*({sx}*W/2*cos(ld(1))-({sy})*H/2*sin(ld(1)))+ld(2)*(W-4)/100'"
            ));
            corners.push(format!(
                "y{k}='{vars}H/2+ld(0)*({sx}*W/2*sin(ld(1))+({sy})*H/2*cos(ld(1)))+ld(3)*(H-4)/100'"
            ));
        }
        let eval = if kx || ky || ks || kr {
            ":eval=frame"
        } else {
            ""
        };
        out.push_str(&format!(
            ",pad=w=iw+4:h=ih+4:x=2:y=2:color={black},perspective={}:sense=destination:interpolation=cubic{eval},crop=w=iw-4:h=ih-4:x=2:y=2",
            corners.join(":")
        ));
    }

    let tv = format!("(T-{:.6})", if on_black { pre } else { base });
    let (opacity, ko) = animated(fx, "opacity", &tv);
    if ko {
        let e = format!("({opacity})/100");
        out.push_str(&if on_black {
            format!(",geq=lum='(lum(X,Y)-16)*{e}+16':cb='(cb(X,Y)-128)*{e}+128':cr='(cr(X,Y)-128)*{e}+128'")
        } else {
            format!(",geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='alpha(X,Y)*{e}'")
        });
    } else if t.opacity < 100.0 {
        let o = t.opacity / 100.0;
        out.push_str(&if on_black {
            format!(
                ",lutyuv=y='(val-16)*{o:.6}+16':u='(val-128)*{o:.6}+128':v='(val-128)*{o:.6}+128'"
            )
        } else {
            format!(",lut=a='val*{o:.6}'")
        });
    }
    out
}

/// What goes before a placed picture's timing filter (playing backwards)
/// and the filter that puts its frames on the grid (smooth slow motion, or
/// `fps`).
pub(crate) fn placed_timing(
    fx: &Effects,
    kind: MediaKind,
    speed: f64,
    fps: u32,
) -> (String, String) {
    if kind == MediaKind::Image {
        return (String::new(), format!("fps={fps}"));
    }
    let reverse = if fx.playback.reverse {
        "reverse,".to_string()
    } else {
        String::new()
    };
    (reverse, frame_step(fx, speed, fps))
}

/// A placed sound's re-timing (backwards, and its tempo) before its volume,
/// or `None` to keep the usual one.
pub(crate) fn placed_tempo(fx: &Effects, speed: f64) -> Option<String> {
    let pitch = !fx.playback.keep_pitch && !is_normal(speed);
    if !fx.playback.reverse && !pitch {
        return None;
    }
    let mut out = String::new();
    if fx.playback.reverse {
        out.push_str("areverse,");
    }
    if !is_normal(speed) {
        out.push_str(&tempo(speed, fx.playback.keep_pitch));
        out.push(',');
    }
    Some(out)
}

/// A placed picture `[ov{k}]` blended into `[{under}]` with a blend mode
/// other than normal, as `[vo{k}]`; `None` for normal (an overlay). The
/// picture is laid on a neutral colour (one that leaves what's under it as
/// it is in that mode), blended with the video under it in RGB, and the
/// result replaces the video only while the picture shows.
pub(crate) fn blend(
    fx: &Effects,
    under: &str,
    k: usize,
    (start, end): (f64, f64),
    (w, h): (u32, u32),
    fps: u32,
) -> Option<String> {
    let (neutral, mode) = match fx.transform.blend.as_str() {
        "multiply" => ("white", "all_mode=multiply"),
        "screen" => ("black", "all_mode=screen"),
        "add" => ("black", "all_mode=addition"),
        "difference" => ("black", "all_mode=difference"),
        "overlay" => ("0x808080", "all_mode=overlay"),
        // Soft light (the pegtop formula): even at grey 128.
        "soft-light" => ("0x808080", "all_expr='(255-2*B)*A*A/65025+2*B*A/255'"),
        _ => return None,
    };
    Some(format!(
        "[{under}]split[bu{k}][bs{k}];\n\
         color=c={neutral}:s={w}x{h}:r={fps},format=gbrp[bn{k}];\n\
         [bn{k}][ov{k}]overlay=eof_action=pass:format=gbrp[bt{k}];\n\
         [bs{k}]format=gbrp[bb{k}];\n\
         [bb{k}][bt{k}]blend={mode}:shortest=1,format=yuv420p[bx{k}];\n\
         [bu{k}][bx{k}]overlay=eof_action=pass:enable='between(t,{start:.3},{end:.3})',format=yuv420p[vo{k}];\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Playback, Transform, TransformValues};

    fn seg(a: f64, b: f64, speed: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: "m1".into(),
            src_start: a,
            src_end: b,
            out_start: 0.0,
            out_end: (b - a) / speed,
            speed,
            freeze: false,
        }
    }

    #[test]
    fn plain_pieces_get_no_extra_filters() {
        let fx = Effects::default();
        assert!(piece_picture(&seg(1.0, 2.0, 0.5), &fx, (0, 0), 30, (0.0, 0.0)).is_none());
        assert!(piece_sound(&seg(1.0, 2.0, 0.5), 0, &fx, (0, 0), (0.0, 0.0)).is_none());
        assert_eq!(look(&fx, 30, 0.0, 0.0, true), "");
        assert_eq!(gain(&fx), "");
        assert_eq!(
            placed_timing(&fx, MediaKind::Video, 2.0, 30),
            (String::new(), "fps=30".into())
        );
        assert!(placed_tempo(&fx, 2.0).is_none());
        assert!(blend(&fx, "vcat", 0, (0.0, 1.0), (960, 540), 30).is_none());
    }

    #[test]
    fn a_ramp_maps_each_step_and_ends_exactly_on_the_piece_length() {
        // 8 s of footage from 50% to 200%.
        let mut s = seg(0.0, 8.0, crate::piece::ramp_speed(0.5, 2.0));
        s.out_end = (s.out_end * 30.0).floor() / 30.0;
        let e = ramp_time(&s, 0.5, 2.0, 0.0);
        // Evaluate the expression's branches by hand at the step bounds.
        let speeds = ramp_steps(0.5, 2.0);
        let raw: f64 = speeds.iter().map(|v| 1.0 / v).sum();
        let c = s.out_len() / raw;
        assert!(
            e.starts_with("if(lt(T,1.000000),0.000000+(T-0.000000)*"),
            "{e}"
        );
        assert!(e.contains(&format!("{:.6}", c / 0.5)), "{e}");
        let last_start: f64 = speeds[..7].iter().map(|v| c / v).sum();
        assert!((last_start + c / speeds[7] - s.out_len()).abs() < 1e-9);
    }

    #[test]
    fn keyframes_become_a_line_through_the_keys() {
        let fx = Effects {
            keys: vec![
                (
                    1.0,
                    TransformValues {
                        x: Some(0.0),
                        ..Default::default()
                    },
                ),
                (
                    3.0,
                    TransformValues {
                        x: Some(50.0),
                        ..Default::default()
                    },
                ),
            ],
            ..Effects::default()
        };
        let (e, keyed) = animated(&fx, "x", "t");
        assert!(keyed);
        assert_eq!(
            e,
            "if(lt(t,1.000000),0.000000,if(lt(t,3.000000),0.000000+(25.000000)*(t-1.000000),50.000000))"
        );
        let (still, keyed) = animated(&fx, "scale", "t");
        assert_eq!((still.as_str(), keyed), ("100.000000", false));
    }

    #[test]
    fn a_look_crops_moves_and_fades() {
        let fx = Effects {
            transform: Transform {
                x: 50.0,
                opacity: 50.0,
                crop: crate::model::Crop {
                    left: 10.0,
                    ..Default::default()
                },
                ..Transform::default()
            },
            ..Effects::default()
        };
        let main = look(&fx, 30, 0.0, 0.0, true);
        assert!(
            main.starts_with(",drawbox=x=0:y=0:w=iw*0.100000:h=ih:color=black:t=fill,pad="),
            "{main}"
        );
        assert!(
            main.contains("perspective=x0='") && !main.contains("eval=frame"),
            "{main}"
        );
        assert!(main.ends_with("lutyuv=y='(val-16)*0.500000+16':u='(val-128)*0.500000+128':v='(val-128)*0.500000+128'"), "{main}");
        let placed = look(&fx, 30, 0.0, 2.0, false);
        assert!(
            placed.contains("color=black@0:t=fill:replace=1")
                && placed.ends_with(",lut=a='val*0.500000'"),
            "{placed}"
        );
    }

    #[test]
    fn freezes_hold_one_frame_in_silence() {
        let mut s = seg(2.0, 2.0, 1.0);
        s.freeze = true;
        s.out_end = 2.0;
        let v = piece_picture(&s, &Effects::default(), (0, 1), 30, (0.0, 0.0)).unwrap();
        assert!(
            v.starts_with("[v0_1]trim=start=1.9917:end=2.0250,setpts=PTS-STARTPTS,fps=30,tpad="),
            "{v}"
        );
        assert!(v.contains("trim=duration=2.0000"), "{v}");
        let a = piece_sound(&s, 3, &Effects::default(), (0, 1), (0.0, 0.0)).unwrap();
        assert!(
            a.starts_with(
                "[a0_1]atrim=start=2.0000:duration=2.0000,asetpts=PTS-STARTPTS,volume=0,apad"
            ),
            "{a}"
        );
    }

    #[test]
    fn backwards_and_tape_speed_change_the_sound() {
        let fx = Effects {
            playback: Playback {
                reverse: true,
                keep_pitch: false,
                ..Playback::default()
            },
            ..Effects::default()
        };
        let a = piece_sound(&seg(1.0, 3.0, 2.0), 0, &fx, (0, 0), (0.0, 0.0)).unwrap();
        assert!(
            a.ends_with(",areverse,asetrate=96000,aresample=48000,apad,atrim=end=1.0000"),
            "{a}"
        );
        let v = piece_picture(&seg(1.0, 3.0, 2.0), &fx, (0, 0), 30, (0.0, 0.0)).unwrap();
        assert!(
            v.ends_with(",setpts=PTS-STARTPTS,reverse,setpts=PTS/2.000000,fps=30"),
            "{v}"
        );
    }
}
