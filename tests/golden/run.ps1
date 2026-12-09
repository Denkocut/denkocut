# SPDX-License-Identifier: AGPL-3.0-only
# End-to-end golden test: generated media -> init -> analyze -> apply -> export -> checks
# (cut points on the frame grid, captions on their words, duration, loudness, black and frozen frames),
# then joins, picture tools, a grade and a graphic, each on its own version.
# Usage (from the repo root):  powershell -File tests/golden/run.ps1   (Windows)
#                              pwsh tests/golden/run.ps1                (macOS, PowerShell 7)
# Needs: FFmpeg on PATH, whisper-cli + a model (see `denkocut doctor`).

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$media = Join-Path $PSScriptRoot "media"
# Cargo's build folder: CARGO_TARGET_DIR when set, as cargo itself does.
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
# Windows PowerShell 5.1 has no $IsWindows; OS is set on Windows only.
$onWindows = $env:OS -eq "Windows_NT"
$cli = Join-Path (Join-Path $targetDir "debug") $(if ($onWindows) { "denkocut.exe" } else { "denkocut" })
$failures = @()

function Check($condition, $message) {
    if ($condition) { Write-Output "  ok   $message" } else { Write-Output "  FAIL $message"; $script:failures += $message }
}

function Run-Cli([string[]]$cliArgs) {
    # Progress goes to stderr; Windows PowerShell treats that as an error under "Stop".
    $ErrorActionPreference = "Continue"
    $raw = & $cli @cliArgs --json 2>$null
    $result = $raw | ConvertFrom-Json
    if (-not $result.ok) { throw "denkocut $($cliArgs -join ' ') failed: $($result.error)" }
    return $result.result
}

Write-Output "Building the CLI ..."
Push-Location $root
cargo build -q -p denkocut-cli
Pop-Location

if (-not (Test-Path (Join-Path $media "talking.mp4"))) {
    if ($onWindows) {
        & (Join-Path $PSScriptRoot "make-media.ps1") | Out-Null
    } else {
        & bash (Join-Path $PSScriptRoot "make-media.sh") | Out-Null
    }
}
Remove-Item -Recurse -Force (Join-Path $media ".denkocut"), (Join-Path $media "exports") -ErrorAction SilentlyContinue

Write-Output "init"
$init = Run-Cli @("init", $media)
Check ($init.status.clips.Count -eq 2) "two clips found"

Write-Output "analyze"
$analysis = Run-Cli @("analyze", $media)
$labels = $analysis.proposals | ForEach-Object { $_.summary }
Check (($labels | Where-Object { $_ -like "Remove * pause*" }).Count -eq 1) "pauses proposed"
Check (($labels | Where-Object { $_ -like "*repeated take*" }).Count -eq 1) "the restarted sentence is proposed as a retake"
Check (($labels | Where-Object { $_ -like "Leave out clip*" }).Count -eq 1) "the B-roll clip (no speech) is proposed to be left out"
$untouched = $init.status.edit.planned_duration
Check ([math]::Abs($analysis.planned_duration - $untouched) -lt 0.001) "nothing changes before proposals are applied"

Write-Output "apply"
$applied = Run-Cli @("apply", $media, "--all", "--as", "human")
Check ($applied.planned_duration -gt 8 -and $applied.planned_duration -lt $untouched - 8) "edit is tightened by more than 8 s (from $untouched s to $($applied.planned_duration) s)"

Write-Output "undo + re-apply (nothing is lost)"
$undo = Run-Cli @("undo", $media, "p1")
Check ($undo.planned_duration -gt $applied.planned_duration) "undo brings the pauses back"
$redo = Run-Cli @("apply", $media, "p1")
Check ([math]::Abs($redo.planned_duration - $applied.planned_duration) -lt 0.001) "re-applying restores the same edit"

Write-Output "sound"
$sound = Run-Cli @("sound", $media)
$talk = $sound.clips | Where-Object { $_.path -like "talking*" }
Check ($talk -and $talk.voice_over_room_db -gt 10) "the talking clip's voice measures well above its room ($($talk.speech_lufs) LUFS over $($talk.room_lufs))"
$null = Run-Cli @("voice", $media, "--media", $talk.media, "--clean", "noise", "--apply")
$cleaned = (Run-Cli @("sound", $media, "--media", $talk.media)).clips[0]
Check ($cleaned.voice.strength -eq "light" -and $null -ne $cleaned.cleaned.speech_lufs) "a cleanup is light unless asked, and the cleaned sound is measured"
Check ([math]::Abs($cleaned.cleaned.speech_lufs - $talk.speech_lufs) -lt 1.5) "a light cleanup keeps the voice's level ($($cleaned.cleaned.speech_lufs) LUFS, was $($talk.speech_lufs))"
$null = Run-Cli @("gain", $media, "--media", $talk.media, "--db", "2", "--apply")
$leveled = (Run-Cli @("status", $media)).clips | Where-Object { $_.id -eq $talk.media }
Check ($leveled.level_db -eq 2) "a clip keeps its own level (gain --media)"
$null = Run-Cli @("gain", $media, "--media", $talk.media, "--db", "0", "--apply")
$roomOff = Run-Cli @("audio", $media, "--room-tone", "off", "--apply")
$roomOn = Run-Cli @("audio", $media, "--room-tone", "on", "--apply")
Check ($roomOff.audio_settings.room_tone -eq $false -and $roomOn.audio_settings.room_tone -eq $true) "room tone switches off and on"

foreach ($target in @("16x9", "9x16")) {
    Write-Output "export $target"
    $export = Run-Cli @("export", $media, "--target", $target)
    Check ($LASTEXITCODE -eq 0) "$target export exits 0 (3 would mean a failed check)"
    Check (Test-Path $export.render.output) "$target video written"
    Check ($export.render.srt -and (Test-Path $export.render.srt)) "$target captions file written"
    Check $export.checks.passed "$target passes the quality checks"
    Check ($null -ne $export.render.loudness.speech_lufs) "$target loudness is measured on the speech too"
    foreach ($name in @("cut_points", "caption_timing")) {
        $found = $export.checks.checks | Where-Object { $_.name -eq $name }
        Check ($found -and $found.passed) "$target $name checked and passed"
    }
    foreach ($c in $export.checks.checks) { Write-Output "         $($c.name): $($c.detail)" }
}

Write-Output "export presets (vertical + audio-mp3)"
$presets = Run-Cli @("export", $media, "--preset", "vertical", "--preset", "audio-mp3")
Check ($LASTEXITCODE -eq 0) "preset export exits 0 (3 would mean a failed check)"
Check ($presets.files.Count -eq 2) "one file per preset"
foreach ($f in $presets.files) {
    Check ((Test-Path $f.path) -and $f.size_bytes -gt 0) "$($f.preset) written to $(Split-Path $f.path -Leaf)"
    Check $f.passed "$($f.preset) passes the quality checks"
}
Check $presets.checks.passed "every preset passes"
$vertical = $presets.checks.files | Where-Object { $_.preset -eq "vertical" }
foreach ($name in @("cut_points", "caption_timing", "loudness")) {
    $found = $vertical.checks | Where-Object { $_.name -eq $name }
    Check ($found -and $found.passed) "vertical $name checked and passed"
}
$sound = $presets.checks.files | Where-Object { $_.preset -eq "audio-mp3" }
Check ((($sound.checks | ForEach-Object { $_.name } | Sort-Object) -join ",") -eq "loudness,speech_loudness,true_peak") "audio-mp3 is checked for sound only: loudness, speech loudness and true peak"
foreach ($r in $presets.checks.files) {
    foreach ($c in $r.checks) { Write-Output "         $($r.preset) $($c.name): $($c.detail)" }
}

Write-Output "joins on their own version (a wipe, a J cut and a gap)"
$version = Run-Cli @("version", $media, "--action", "new", "--name", "Joins")
Check ($version.current -eq "alt1") "a new version is made and current"
$timeline = Run-Cli @("timeline", $media)
$cuts = @($timeline.cuts | Where-Object { -not $_.continuous -and $_.gap -eq 0 })
Check ($cuts.Count -ge 2) "the edit has at least two cuts ($($cuts.Count))"
$lengthBefore = $timeline.duration
$wipe = Run-Cli @("transition", $media, "--at", "$($cuts[0].at)", "--kind", "wipe", "--duration", "0.5", "--apply", "--as", "human")
Check ($wipe.seconds_used -gt 0) "the wipe renders ($($wipe.seconds_used) s)"
$jcut = Run-Cli @("audio-cut", $media, "--at", "$($cuts[1].at)", "--kind", "j", "--seconds", "0.3", "--apply", "--as", "human")
Check ($jcut.seconds_used -gt 0) "the J cut renders ($($jcut.seconds_used) s)"
$pieces = @($timeline.segments | Where-Object { $_.kind -ne "gap" })
$middle = $pieces[[math]::Floor($pieces.Count / 2)]
$gap = Run-Cli @("delete", $media, "--at", "$(($middle.out_start + $middle.out_end) / 2)", "--gap", "true", "--apply", "--as", "human")
Check ([math]::Abs($gap.planned_duration - $lengthBefore) -lt 0.001) "a gap keeps the length ($($gap.planned_duration) s)"
$export = Run-Cli @("export", $media, "--target", "16x9")
Check ($LASTEXITCODE -eq 0) "joins export exits 0 (3 would mean a failed check)"
Check $export.checks.passed "joins export passes the quality checks"
foreach ($c in $export.checks.checks) { Write-Output "         $($c.name): $($c.detail)" }
Run-Cli @("version", $media, "--action", "switch", "--id", "main") | Out-Null
$main = Run-Cli @("status", $media)
Check ([math]::Abs($main.edit.planned_duration - $applied.planned_duration) -lt 0.001) "Main is unchanged by the other version"

Write-Output "speed, a freeze frame and a transform on their own version"
$version = Run-Cli @("version", $media, "--action", "new", "--name", "Picture", "--from", "main")
$slow = Run-Cli @("speed", $media, "--at", "1", "--percent", "50", "--apply", "--as", "human")
Check ([math]::Abs($slow.after_seconds - 2 * $slow.before_seconds) -lt 0.1) "50% doubles the piece ($($slow.before_seconds) s -> $($slow.after_seconds) s)"
$freeze = Run-Cli @("freeze", $media, "--at", "2", "--seconds", "1", "--apply", "--as", "human")
Check ([math]::Abs($freeze.after_seconds - $freeze.before_seconds - 1) -lt 0.001) "a 1 s freeze adds 1 s"
$timeline = Run-Cli @("timeline", $media)
$last = @($timeline.segments | Where-Object { $_.kind -eq "piece" })[-1]
Run-Cli @("transform", $media, "--at", "$(($last.out_start + $last.out_end) / 2)", "--scale", "80", "--x", "10", "--rotation", "3", "--apply", "--as", "human") | Out-Null
$export = Run-Cli @("export", $media, "--target", "16x9")
Check ($LASTEXITCODE -eq 0) "picture export exits 0 (3 would mean a failed check)"
Check $export.checks.passed "picture export passes the quality checks"
foreach ($name in @("cut_points", "caption_timing")) {
    $found = $export.checks.checks | Where-Object { $_.name -eq $name }
    Check ($found -and $found.passed) "picture $name checked and passed"
}
foreach ($c in $export.checks.checks) { Write-Output "         $($c.name): $($c.detail)" }
Run-Cli @("version", $media, "--action", "switch", "--id", "main") | Out-Null

Write-Output "a colour grade on its own version"
Run-Cli @("version", $media, "--action", "new", "--name", "Colour", "--from", "main") | Out-Null
$talk = (Run-Cli @("timeline", $media)).segments[0].media_id
$grade = Run-Cli @("grade", $media, "--media", $talk, "--look", "film", "--exposure", "0.3", "--curve", "luma:25/20,75/82", "--skin-protect", "true", "--vignette", "30", "--apply", "--as", "human")
Check ($grade.proposal.operation.type -eq "set_grade") "the grade is recorded"
Run-Cli @("grade", $media, "--at", "1", "--temperature", "-20", "--saturation", "15", "--apply", "--as", "human") | Out-Null
$timeline = Run-Cli @("timeline", $media)
Check (@($timeline.segments | Where-Object { $_.kind -eq "piece" -and -not $_.graded }).Count -eq 0) "every piece of the talking clip is graded"
$lut = Run-Cli @("lut", $media, "--at", "1")
Check ((Test-Path $lut.path) -and $lut.size -eq 33) "the preview's LUT is written ($(Split-Path $lut.path -Leaf))"
foreach ($target in @("16x9", "9x16")) {
    $export = Run-Cli @("export", $media, "--target", $target)
    Check ($LASTEXITCODE -eq 0) "graded $target export exits 0 (3 would mean a failed check)"
    Check $export.checks.passed "graded $target export passes the quality checks"
    $graph = Get-Content (Join-Path $media ".denkocut\renders\graph-$target-final.txt") -Raw
    Check ($graph.Contains("lut3d=file=../cache/luts/$(Split-Path $lut.path -Leaf)")) "graded $target export uses the preview's LUT"
    foreach ($c in $export.checks.checks) { Write-Output "         $($c.name): $($c.detail)" }
}
Run-Cli @("version", $media, "--action", "switch", "--id", "main") | Out-Null

Write-Output "a graphic on a B-roll moment, on its own version"
Run-Cli @("version", $media, "--action", "new", "--name", "Graphics", "--from", "main") | Out-Null
$spoken = (Run-Cli @("transcript", $media, "--format", "words")).media | Where-Object { $_.words.Count -gt 0 } | Select-Object -First 1
$kept = @($spoken.words | Where-Object { $_.kept })
$moment = Run-Cli @("moments", $media, "--action", "add", "--words", "$($kept[2].id)..$($kept[4].id)", "--kind", "graphic", "--brief", "Stat: the headline number")
$mo = $moment.added[0]
Check ($mo -eq "mo1") "the moment is added as mo1"
$placed = Run-Cli @("graphic", $media, "--moment", $mo, "--layout", "stat", "--main", "40%", "--small", "growth in a year", "--seconds", "3", "--blend", "drift,grain", "--apply", "--as", "human")
$item = $placed.item
Check ($placed.proposal.status -eq "applied") "a graphic placed by you applies at once"
$state = (Run-Cli @("moments", $media)).moments | Where-Object { $_.id -eq $mo }
Check ($state.state -eq "placed" -and $state.item -eq $item) "the moment shows its graphic placed ($($state.state))"
foreach ($target in @("16x9", "9x16")) {
    $render = Run-Cli @("graphic-render", $media, "--item", $item, "--target", $target, "--dry-run")
    Check ($render.status -eq "missing" -and $render.frames -eq [math]::Round(3 * $render.fps)) "$target graphic will be drawn: $($render.frames) frames at $($render.width)x$($render.height)"
    $export = Run-Cli @("export", $media, "--target", $target)
    Check ($LASTEXITCODE -eq 0) "$target export with a graphic exits 0 (3 would mean a failed check)"
    Check $export.checks.passed "$target export with a graphic passes the quality checks"
    Check (Test-Path $render.path) "$target export drew the graphic itself"
    Check ($export.render.ffmpeg_args -contains $render.path) "$target export lays the graphic's render over the picture"
    $graph = Get-Content (Join-Path $media ".denkocut\renders\graph-$target-final.txt") -Raw
    Check ($graph.Contains("crop=w=$($export.render.width):h=$($export.render.height)") -and $graph.Contains("noise=c0s=")) "$target graphic drifts and has grain"
    foreach ($name in @("cut_points", "caption_timing", "graphics")) {
        $found = $export.checks.checks | Where-Object { $_.name -eq $name }
        Check ($found -and $found.passed) "$target $name checked and passed"
    }
    foreach ($c in $export.checks.checks) { Write-Output "         $($c.name): $($c.detail)" }
}
Run-Cli @("version", $media, "--action", "switch", "--id", "main") | Out-Null

if ($failures.Count -gt 0) {
    Write-Output "`n$($failures.Count) check(s) failed."
    exit 1
}
Write-Output "`nAll golden checks passed."
