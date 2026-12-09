# SPDX-License-Identifier: AGPL-3.0-only
"""Speech-to-text eval: each engine's transcript of real videos, scored
against the captions their creators uploaded.

Usage (from the repo root, after `cargo build`):
    tools/speech-eval-venv/Scripts/python tests/speech-eval/eval.py fetch
    tools/speech-eval-venv/Scripts/python tests/speech-eval/eval.py run [engine ...]
    tools/speech-eval-venv/Scripts/python tests/speech-eval/eval.py score
    tools/speech-eval-venv/Scripts/python tests/speech-eval/eval.py report   (report.html)

Needs: yt-dlp in tools/yt-dlp/, FFmpeg on PATH, the speech models in models/,
and `pip install jiwer "whisper-normalizer<0.1"` (MIT/Apache) in the venv.
Audio, captions and results go in samples/speech-eval/ (git-ignored); delete
the folder when done.

Score (0-100) = 40% words right (100 x (1 - WER), Whisper's English
normalizer, fillers left out and stutters collapsed on both sides, so writing
down what was really said costs nothing) + 25% names and terms spelled right
+ 20% fillers and stutters (F1 against the ones both engine families heard,
Whisper and Parakeet, within 0.6 s) + 15% caption cues whose first word lands
within 0.5 s. Speed is reported beside the score, not in it.
"""

import html
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

import jiwer
from whisper_normalizer.english import EnglishTextNormalizer

ROOT = Path(__file__).resolve().parents[2]
VIDEOS = json.loads((Path(__file__).parent / "videos.json").read_text(encoding="utf-8"))
OUT = ROOT / "samples" / "speech-eval"
YT_DLP = ROOT / "tools" / "yt-dlp" / ("yt-dlp.exe" if os.name == "nt" else "yt-dlp")
CLI = ROOT / "target" / "debug" / ("denkocut.exe" if os.name == "nt" else "denkocut")
MODELS = ROOT / "models"

# name: (engine, environment, use the video's terms)
ENGINES = {
    "whisper-small": ("whisper", {"DENKOCUT_WHISPER_MODEL": str(MODELS / "ggml-small.bin")}, False),
    "whisper-turbo": ("whisper", {"DENKOCUT_WHISPER_MODEL": str(MODELS / "ggml-large-v3-turbo-q5_0.bin")}, False),
    "whisper-turbo+terms": ("whisper", {"DENKOCUT_WHISPER_MODEL": str(MODELS / "ggml-large-v3-turbo-q5_0.bin")}, True),
    "parakeet-v2": ("parakeet-v2", {"DENKOCUT_PARAKEET_MODEL": str(MODELS / "parakeet-tdt-0.6b-v2-int8")}, False),
    "parakeet-v3": ("parakeet-v3", {"DENKOCUT_PARAKEET_MODEL": str(MODELS / "parakeet-tdt-0.6b-v3-int8")}, False),
    # The same Deepgram request DenkoCut's cloud sends; the key comes from the keychain or DEEPGRAM_API_KEY. Billed per minute.
    "deepgram-nova3": ("deepgram", {}, False),
    "deepgram-nova3+terms": ("deepgram", {}, True),
}
FILLERS = {"um", "umm", "uh", "uhh", "uhm", "erm", "er", "ah", "hmm", "mm"}
NOT_TERMS = {"I", "I'm", "I'll", "I've", "I'd", "OK", "Okay", "Oh", "So", "And", "But", "Yeah", "Hey", "Mr", "Dr"}


def cli(*args, env=None):
    r = subprocess.run([str(CLI), "--json", *args], capture_output=True, text=True, encoding="utf-8", env={**os.environ, **(env or {})})
    out = json.loads(r.stdout)
    if not out.get("ok"):
        raise RuntimeError(f"denkocut {' '.join(args)}: {out.get('error')}")
    return out["result"]


def fetch():
    for v in VIDEOS:
        folder = OUT / v["id"]
        if (folder / "audio.m4a").exists():
            continue
        folder.mkdir(parents=True, exist_ok=True)
        subprocess.run([
            str(YT_DLP), "--no-warnings", "-f", "bestaudio[ext=m4a]/bestaudio", "-x", "--audio-format", "m4a",
            "--download-sections", f"*{v['start']}-{v['end']}", "--force-keyframes-at-cuts",
            "--write-subs", "--no-write-auto-subs", "--sub-langs", v["subs"], "--sub-format", "vtt",
            "-o", str(folder / "audio.%(ext)s"), f"https://www.youtube.com/watch?v={v['id']}",
        ], check=True)


def run(names):
    results = OUT / "results"
    results.mkdir(parents=True, exist_ok=True)
    for v in VIDEOS:
        folder = OUT / v["id"]
        cli("init", str(folder))
        for name in names:
            result = results / f"{v['id']}.{name}.json"
            if result.exists():  # already run: delete it to run again
                continue
            engine, env, use_terms = ENGINES[name]
            # A service gets the sound only on a person's say-so; running this eval is that.
            args = ["transcribe", str(folder), "--engine", engine, "--force", "--as", "human"]
            if use_terms and v.get("terms"):
                args += ["--terms", ", ".join(v["terms"])]
            began = time.monotonic()
            try:
                cli(*args, env=env)
            except RuntimeError as e:
                print(f"{v['id']} {name}: FAILED {e}", flush=True)
                continue
            seconds = time.monotonic() - began
            media = cli("transcript", str(folder), "--format", "words")["media"][0]
            result.write_text(json.dumps({"seconds": seconds, "words": media["words"]}), encoding="utf-8")
            print(f"{v['id']} {name}: {len(media['words'])} words in {seconds:.0f} s", flush=True)


def stamp(t):
    h, m, s = t.split(":") if t.count(":") == 2 else ("0", *t.split(":"))
    return int(h) * 3600 + int(m) * 60 + float(s)


def cues(path, start, end):
    """The caption cues wholly inside the downloaded section, in clip time."""
    out = []
    for block in re.split(r"\n\s*\n", path.read_text(encoding="utf-8")):
        lines = block.strip().splitlines()
        timing = next((i for i, line in enumerate(lines) if "-->" in line), None)
        if timing is None:
            continue
        a, b = (stamp(x.strip().split()[0]) for x in lines[timing].split("-->"))
        text = html.unescape(re.sub(r"<[^>]+>", "", " ".join(lines[timing + 1:])))
        text = re.sub("[‘’]", "'", text)  # curly apostrophes: the normalizer only expands straight ones
        # Sound tags ([Music], (laughs)) and speaker marks (>>, "- ", "JANE DOE: ").
        text = re.sub(r"\[[^\]]*\]|\([^)]*\)|>>|^\s*-\s|^[A-Z][A-Z .'-]+:\s", " ", text)
        if a >= start and b <= end and text.strip():
            out.append((a - start, b - start, " ".join(text.split())))
    return out


def plain(word):
    return re.sub(r"[^\w']", "", word.lower().replace("’", "'"))


def terms_in(text):
    words, found, sentence_start = text.split(), [], True
    for w in words:
        bare = w.strip(".,!?;:\"()")
        if bare and bare not in NOT_TERMS and (
            re.search(r"[a-z][A-Z]|[A-Z]{2}", bare) or (re.search(r"\d", bare) and re.search(r"[A-Za-z]", bare))
            or (bare[0].isupper() and not sentence_start)
        ):
            found.append(bare.lower())
        sentence_start = w.endswith((".", "!", "?"))
    return found


def collapse(tokens):
    """Repeated runs of one to three words kept once: "as as as" -> "as",
    "which is which is" -> "which is"."""
    out, changed = list(tokens), True
    while changed:
        changed = False
        for n in (3, 2, 1):
            kept, i = [], 0
            while i < len(out):
                if i + 2 * n <= len(out) and out[i:i + n] == out[i + n:i + 2 * n]:
                    i += n
                    changed = True
                else:
                    kept.append(out[i])
                    i += 1
            out = kept
    return out


def disfluencies(video_cues, words):
    """The fillers and stutters an engine wrote, as (time, what it wrote)."""
    lo, hi = video_cues[0][0] - 0.5, video_cues[-1][1] + 0.5
    toks = [(plain(w["text"]), w["start"], w["text"]) for w in words if lo <= w["start"] <= hi and plain(w["text"])]
    out = []
    for i, (p, at, raw) in enumerate(toks):
        if p in FILLERS:
            out.append((at, raw))
        elif i >= 1 and p == toks[i - 1][0]:
            out.append((toks[i - 1][1], f"{toks[i - 1][2]} {raw}"))
        elif i >= 3 and [t[0] for t in toks[i - 1:i + 1]] == [t[0] for t in toks[i - 3:i - 1]]:
            out.append((toks[i - 3][1], " ".join(t[2] for t in toks[i - 3:i + 1])))
    # One moment per stumble: "you, you, you, you" is one stutter, not three.
    merged = []
    for at, text in sorted(out):
        if merged and at - merged[-1][2] <= 1.0:
            merged[-1] = (merged[-1][0], f"{merged[-1][1]} / {text}", at)
        else:
            merged.append((at, text, at))
    return [(at, text) for at, text, _ in merged]


AGREE = 0.6  # seconds: Whisper's word times drift, so not tighter


def agreed(events):
    """Group every engine's fillers and stutters by moment. A moment both
    families heard (Whisper and Parakeet, built very differently) counts as
    really said."""
    flat = sorted((at, name, text) for name, evs in events.items() for at, text in evs)
    moments = []
    for at, name, text in flat:
        m = moments[-1] if moments else None
        if m and at - m["at"] <= AGREE and name not in m["by"]:
            m["by"][name] = text
        else:
            moments.append({"at": at, "by": {name: text}})
    for m in moments:
        # Only these two vote, so a service added later is scored against the same reference.
        m["real"] = len({n.split("-")[0] for n in m["by"]} & {"whisper", "parakeet"}) > 1
    return moments


def load(v):
    """A video's caption cues, each engine's result and its scores."""
    video_cues = cues(next((OUT / v["id"]).glob("audio.*.vtt")), v["start"], v["end"])
    engines = {}
    for name in ENGINES:
        f = OUT / "results" / f"{v['id']}.{name}.json"
        if f.exists():
            engines[name] = json.loads(f.read_text(encoding="utf-8"))
    moments = agreed({name: disfluencies(video_cues, r["words"]) for name, r in engines.items()})
    stats = {}
    for name, r in engines.items():
        s = score_one(video_cues, r["words"])
        s["seconds"], s["audio"] = r["seconds"], v["end"] - v["start"]
        s["dis_real"] = sum(m["real"] for m in moments)
        s["dis_caught"] = sum(m["real"] and name in m["by"] for m in moments)
        s["dis_written"] = sum(name in m["by"] for m in moments)
        stats[name] = s
    return video_cues, engines, stats, moments


def f1(caught, real, written):
    recall, precision = (caught / real if real else 0.0), (caught / written if written else 0.0)
    return 100.0 * 2 * recall * precision / (recall + precision) if recall + precision else 0.0


def score_one(video_cues, words):
    lo, hi = video_cues[0][0] - 0.5, video_cues[-1][1] + 0.5
    words = [w for w in words if lo <= w["start"] <= hi]
    ref_text = " ".join(c[2] for c in video_cues)
    hyp_text = re.sub("[‘’]", "'", " ".join(w["text"] for w in words))
    norm = EnglishTextNormalizer()
    ref_norm, hyp_norm = collapse(norm(ref_text).split()), collapse(norm(hyp_text).split())
    m = jiwer.process_words(" ".join(ref_norm) or "-", " ".join(hyp_norm) or "-")
    ref_words = len(ref_norm)
    errors = m.substitutions + m.deletions + m.insertions

    want = terms_in(ref_text)
    have = [w.strip(".,!?;:\"()").lower() for w in hyp_text.split()]
    terms_right = sum(min(want.count(t), have.count(t)) for t in set(want))

    # Timing: each cue's first word (fillers aside), matched through a plain word alignment.
    ref_tokens, cue_first = [], []
    for c in video_cues:
        toks = [t for t in (plain(x) for x in c[2].split()) if t and t not in FILLERS]
        if toks:
            cue_first.append((len(ref_tokens), c[0]))
            ref_tokens += toks
    hyp_tokens, hyp_times = [], []
    for w in words:
        if plain(w["text"]) and plain(w["text"]) not in FILLERS:
            hyp_tokens.append(plain(w["text"]))
            hyp_times.append(w["start"])
    near = matched = 0
    if ref_tokens and hyp_tokens:
        align = jiwer.process_words(" ".join(ref_tokens), " ".join(hyp_tokens)).alignments[0]
        for i, cue_start in cue_first:
            chunk = next((a for a in align if a.type == "equal" and a.ref_start_idx <= i < a.ref_end_idx), None)
            if chunk:
                matched += 1
                near += abs(hyp_times[chunk.hyp_start_idx + i - chunk.ref_start_idx] - cue_start) <= 0.5
    fillers_ref = sum(plain(x) in FILLERS for x in ref_text.split())
    fillers_hyp = sum(plain(x) in FILLERS for x in hyp_text.split())
    return dict(ref_words=ref_words, errors=errors, terms=len(want), terms_right=terms_right,
                cues=matched, cues_near=near, fillers_ref=fillers_ref, fillers_hyp=fillers_hyp)


def score():
    rows, scored, table = {}, {}, []
    for v in VIDEOS:
        _, _, stats, _ = load(v)
        for name, st in stats.items():
            rows.setdefault(name, []).append((v, st))
            # Captions that look machine-made could favour the engine that made
            # them: shown per video, left out of the overall score.
            if not v.get("machine_captions"):
                scored.setdefault(name, []).append((v, st))

    def total(name, key):
        return sum(s[key] for _, s in scored[name])

    def pct(a, b):
        return 100.0 * a / b if b else 0.0

    lines = ["| Engine | Score | Words right | Names and terms | Fillers and stutters (F1) | caught / really said | written, others agree | Cues within 0.5 s | Speed (x real time) |",
             "|---|---|---|---|---|---|---|---|---|"]
    for name in scored:
        acc = max(0.0, 100.0 - pct(total(name, "errors"), total(name, "ref_words")))
        terms = pct(total(name, "terms_right"), total(name, "terms"))
        timing = pct(total(name, "cues_near"), total(name, "cues"))
        caught, real, written = total(name, "dis_caught"), total(name, "dis_real"), total(name, "dis_written")
        dis = f1(caught, real, written)
        speed = total(name, "audio") / total(name, "seconds")
        table.append((0.4 * acc + 0.25 * terms + 0.2 * dis + 0.15 * timing, name, acc, terms, dis,
                      f"{caught}/{real}", f"{caught}/{written}", timing, speed))
    for sc, name, acc, terms, dis, recall, precision, timing, speed in sorted(table, reverse=True):
        lines.append(f"| {name} | **{sc:.1f}** | {acc:.1f} | {terms:.1f} | {dis:.1f} | {recall} | {precision} | {timing:.1f} | {speed:.1f} |")
    lines += ["", "Per video (WER %, lower is better):", "",
              "| Video | Kind | " + " | ".join(rows) + " |", "|---|---|" + "---|" * len(rows)]
    for v in VIDEOS:
        cells = []
        for name in rows:
            s = next((s for vv, s in rows[name] if vv["id"] == v["id"]), None)
            cells.append(f"{pct(s['errors'], s['ref_words']):.1f}" if s else "-")
        note = " (machine-made captions, not in the score)" if v.get("machine_captions") else ""
        lines.append(f"| {v['title'][:50]}{note} | {v['kind']} | " + " | ".join(cells) + " |")
    report = "\n".join(lines)
    (OUT / "results.md").write_text(report + "\n", encoding="utf-8")
    print(report)


def marked(video_cues, words):
    """Each engine word, or caption word it missed, as (time, kind, text, caption word): kind is
    "same", "wrong" (a different word), "extra" (not in the captions) or "missed"."""
    lo, hi = video_cues[0][0] - 0.5, video_cues[-1][1] + 0.5
    ref = [(t, c[0]) for c in video_cues for t in c[2].split() if plain(t)]
    hyp = [(w["text"], w["start"]) for w in words if lo <= w["start"] <= hi and plain(w["text"])]
    if not ref or not hyp:
        return []
    out = []
    align = jiwer.process_words(" ".join(plain(t) for t, _ in ref), " ".join(plain(t) for t, _ in hyp)).alignments[0]
    for a in align:
        if a.type == "delete":
            out += [(ref[i][1], "missed", ref[i][0], None) for i in range(a.ref_start_idx, a.ref_end_idx)]
        elif a.type == "insert":
            out += [(hyp[j][1], "extra", hyp[j][0], None) for j in range(a.hyp_start_idx, a.hyp_end_idx)]
        else:
            for k in range(a.hyp_end_idx - a.hyp_start_idx):
                text, at = hyp[a.hyp_start_idx + k]
                was = ref[a.ref_start_idx + k][0]
                out.append((at, "same" if a.type == "equal" else "wrong", text, was))
    return out


def report():
    """samples/speech-eval/report.html: each video's captions and transcripts side by side, every 30 s."""
    from html import escape as e
    css = """body{font:15px/1.55 system-ui,sans-serif;max-width:1100px;margin:2rem auto;padding:0 1rem;color:#222}
h2{margin-top:3rem;border-top:2px solid #ddd;padding-top:1rem}table{border-collapse:collapse;margin:.5rem 0 1rem}
td,th{border:1px solid #ddd;padding:.25rem .6rem;text-align:right}th:first-child,td:first-child{text-align:left}
.win{margin:1.2rem 0;padding-top:.4rem;border-top:1px solid #eee}.win>a{font-weight:600}
.row{display:grid;grid-template-columns:11rem 1fr;gap:.8rem;margin:.15rem 0}.who{color:#666;font-size:13px;padding-top:2px}
.ref{background:#f4f4f4;border-radius:4px;padding:0 .3rem}.wrong{background:#ffd7d7;border-radius:3px}
.extra{background:#fff0b8;border-radius:3px}.missed{color:#b00;text-decoration:line-through;opacity:.75}
.key span{padding:0 .3rem;margin-right:.6rem}details{margin:.5rem 0 1rem}summary{cursor:pointer;font-weight:600}"""
    parts = [f"<!DOCTYPE html><meta charset=utf-8><title>Speech eval</title><style>{css}</style>",
             "<h1>Speech-to-text eval: captions against each engine</h1>",
             "<p class=key>Key: <span class=wrong>a different word</span> (hover for the caption's word) "
             "<span class=extra>a word the captions don't have</span> <span class=missed>a caption word the engine missed</span></p>",
             "<p>Fillers and stutters: a moment counts as really said when engines from both families (Whisper and Parakeet) wrote one there, "
             "within 0.6 s. Open each video's list to listen to any of them.</p>",
             "<p>Captions are what the creator uploaded; they are usually cleaned up (no um, uh or repeated words), "
             "so a word marked extra can be a word the speaker really said.</p><ul>"]
    for v in VIDEOS:
        parts.append(f"<li><a href='#{v['id']}'>{e(v['title'])}</a> ({e(v['kind'])})</li>")
    parts.append("</ul>")
    for v in VIDEOS:
        video_cues, engines, stats, moments = load(v)
        url = f"https://www.youtube.com/watch?v={v['id']}"
        mmss = lambda t: f"{int(t // 60)}:{int(t % 60):02d}"
        parts.append(f"<h2 id='{v['id']}'>{e(v['title'])}</h2><p>{e(v['kind'])}. "
                     f"<a href='{url}&t={v['start']}s'>Watch from {mmss(v['start'])}</a> (tested {mmss(v['start'])} to {mmss(v['end'])})"
                     + (". <b>Captions look machine-made: not in the overall score.</b>" if v.get("machine_captions") else "") + "</p>")
        parts.append("<table><tr><th>Engine</th><th>WER %</th><th>Names and terms</th><th>Fillers and stutters: caught / really said</th>"
                     "<th>written, others agree</th><th>Cues within 0.5 s</th><th>Seconds to transcribe</th></tr>")
        for name, s in stats.items():
            parts.append(f"<tr><td>{name}</td><td>{100 * s['errors'] / max(1, s['ref_words']):.1f}</td>"
                         f"<td>{s['terms_right']}/{s['terms']}</td><td>{s['dis_caught']}/{s['dis_real']}</td><td>{s['dis_caught']}/{s['dis_written']}</td>"
                         f"<td>{s['cues_near']}/{s['cues']}</td><td>{s['seconds']:.0f}</td></tr>")
        parts.append("</table>")
        parts.append(f"<details><summary>Fillers and stutters, moment by moment ({sum(m['real'] for m in moments)} heard by both Whisper and Parakeet, "
                     f"{sum(not m['real'] for m in moments)} by one family only): click a time to listen</summary>"
                     "<table><tr><th>Time</th><th>Both families?</th>" + "".join(f"<th>{n}</th>" for n in engines) + "</tr>")
        for m in moments:
            at = v["start"] + m["at"]
            parts.append(f"<tr><td><a href='{url}&t={int(at)}s'>{mmss(at)}</a></td><td>{'yes' if m['real'] else ''}</td>"
                         + "".join(f"<td>{e(m['by'].get(n, ''))}</td>" for n in engines) + "</tr>")
        parts.append("</table></details>")
        marks = {name: marked(video_cues, r["words"]) for name, r in engines.items()}
        for w in range(0, int(v["end"] - v["start"]), 30):
            at = v["start"] + w
            parts.append(f"<div class=win><a href='{url}&t={at}s'>{mmss(at)}</a>")
            ref = " ".join(c[2] for c in video_cues if w <= c[0] < w + 30)
            parts.append(f"<div class=row><div class=who>Captions</div><div class=ref>{e(ref)}</div></div>")
            for name, m in marks.items():
                html_words = []
                for t, kind, text, was in m:
                    if w <= t < w + 30:
                        if kind == "same":
                            html_words.append(e(text))
                        elif kind == "wrong":
                            html_words.append(f"<span class=wrong title='captions: {e(was)}'>{e(text)}</span>")
                        else:
                            html_words.append(f"<span class={kind}>{e(text)}</span>")
                parts.append(f"<div class=row><div class=who>{name}</div><div>{' '.join(html_words)}</div></div>")
            parts.append("</div>")
    (OUT / "report.html").write_text("\n".join(parts), encoding="utf-8")
    print(OUT / "report.html")


if __name__ == "__main__":
    step = sys.argv[1] if len(sys.argv) > 1 else "score"
    if step == "fetch":
        fetch()
    elif step == "run":
        run(sys.argv[2:] or list(ENGINES))
    elif step == "report":
        report()
    else:
        score()
