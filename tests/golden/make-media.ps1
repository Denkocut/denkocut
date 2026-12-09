# SPDX-License-Identifier: AGPL-3.0-only
# Generates golden test media (no real footage) into tests/golden/media:
#   talking.mp4  - a "talking head": test pattern + text-to-speech with long pauses
#                  and a restarted sentence (a retake)
#   broll.mp4    - 4 s of moving pattern with background tone and no speech
# Needs Windows (System.Speech) and FFmpeg on PATH. On macOS, run.ps1 uses make-media.sh.

$ErrorActionPreference = "Stop"
$out = Join-Path $PSScriptRoot "media"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$wav = Join-Path $out "speech.wav"

Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$synth.Rate = 0
$synth.SetOutputToWaveFile($wav)
$ssml = @"
<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="en-US">
  Welcome to the DenkoCut demo.
  <break time="1800ms"/>
  Today we are going to
  <break time="500ms"/>
  Today we are going to learn how to edit a video just by describing what you want.
  <break time="2200ms"/>
  It removes long pauses and repeated takes automatically.
  <break time="1500ms"/>
  Thanks for watching, and see you next time.
  <break time="800ms"/>
</speak>
"@
$synth.SpeakSsml($ssml)
$synth.Dispose()

$talking = Join-Path $out "talking.mp4"
ffmpeg -y -hide_banner -loglevel error `
  -f lavfi -i "testsrc2=size=1280x720:rate=30" -i $wav `
  -shortest -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -b:a 128k $talking

$broll = Join-Path $out "broll.mp4"
ffmpeg -y -hide_banner -loglevel error `
  -f lavfi -i "mandelbrot=size=1280x720:rate=30" -f lavfi -i "sine=frequency=220:sample_rate=48000" `
  -t 4 -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -b:a 96k -af "volume=0.05" $broll

Remove-Item $wav
Write-Output "Generated: $talking, $broll"
