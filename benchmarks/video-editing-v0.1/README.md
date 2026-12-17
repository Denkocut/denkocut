# Video-editing benchmark v0.1: edit logs

7 language models were each given the same raw talking-head footage with the same prompt and the same 73 DenkoCut editing tools and asked to export a 35 to 60 second vertical short with no person helping. This folder has the log of every tool call each model made.

Run on 16 and 17 December 2026. One run per model on one piece of footage: a first look.

## The task

The footage is one 3 minute 44 second phone take of a comic monologue, with repeated takes and pauses of up to 18 seconds. Every run started from the same project: the clip added, transcribed on the computer with word timings (mistakes left in) and indexed for faces and shots.

Every model got this prompt and nothing else from a person:

> You are a professional short-form video editor known for creative storytelling, visual humor and audience retention.
>
> Transform the provided raw talking-head footage into an engaging 35–60 second vertical video suitable for TikTok, Instagram Reels and YouTube Shorts.
>
> You have complete creative freedom over content selection, pacing, captions, motion graphics, B-roll, reframing, transitions and sound design.
>
> Identify the strongest opening hook. Understand the humor and comedic timing of the speaker. Use visual creativity to enhance the jokes and make technical concepts accessible to a general audience.
>
> Prioritize meaningful creative decisions over unnecessary effects. Preserve the speaker's intended meaning and do not fabricate dialogue.
>
> Use the available DenkoCut tools to complete and export the video independently without human intervention.
>
> The final output should be a complete, publishable video in 9:16 aspect ratio.

## The runs

| Model | How it ran | Result | Time | Tool calls (refused) | Generated tokens | Largest conversation | Log |
|---|---|---|---:|---:|---:|---:|---|
| GPT-6.3 Astra | Codex | 58.7 s video | 5:42 | 60 (0) | 1,906 | 54,054 | [log](edit-logs/gpt-6.3-astra.md) |
| Qwen4-35B-A3B | Ollama, Q4_K_M | 60.0 s video | 29:06 | 62 (0) | 62,048 | 180,682 | [log](edit-logs/qwen4-35b-a3b.md) |
| Gemma 4 26B-A4B | Ollama, Q4_K_M | 48.5 s video | 7:42 | 43 (5) | 15,282 | 174,097 | [log](edit-logs/gemma-4-26b-a4b.md) |
| Qwen3.8-27B | Ollama, Q4_K_M | no export: context limit | 17:32 | 23 (0) | 79,221 | 194,364 | [log](edit-logs/qwen3.8-27b.md) |
| GLM-5.3-Flash | OpenRouter, fp8 | no export: context limit | 18:01 | 61 (0) | 54,896 | 195,857 | [log](edit-logs/glm-5.3-flash.md) |
| Claude Opus 5.5 | Claude Code | no export: context limit | 2:48 | 66 (0) | 14,660 | 209,988 | [log](edit-logs/claude-opus-5.5.md) |
| GPT-OSS-20B | Ollama, MXFP4 | no export: never called a tool | 0:37 | 0 | 212 | 65,830 | [log](edit-logs/gpt-oss-20b.md) |

2 extra runs each changed one setting. They are not part of the comparison above.

| Model | What changed | Result | Time | Tool calls (refused) | Generated tokens | Largest conversation | Log |
|---|---|---|---:|---:|---:|---:|---|
| Claude Opus 5.5 | Claude Code handled its own context, with no limit | 58.6 s video | 42:17 | 148 (0) | 36,308 | 325,220 | [log](edit-logs/extra-claude-opus-5.5-no-context-limit.md) |
| Qwen3.8-27B | Thinking set to low | 63.2 s video | 20:53 | 37 (1) | 31,072 | 144,500 | [log](edit-logs/extra-qwen3.8-27b-thinking-low.md) |

## The rules

- **Limits for every run:** 60 minutes, 200 tool calls, 200,000 generated tokens, and a conversation of 196,000 tokens with no summarising and no trimming of old tool results. The system prompt and tool definitions alone take about 74,000 tokens for the Ollama models, 101,000 for Claude Opus 5.5 and 45,000 for GPT-6.3 Astra.
- **A refused call went back to the model as the editor's own error text.** Nothing was retried or repaired.
- **Self-hosted models:** Ollama 0.40.22 on one NVIDIA A100 80 GB, 4-bit quantization, each model's default sampling and thinking.
- **GLM-5.3-Flash:** OpenRouter, pinned to its maker's endpoint.
- **Claude Opus 5.5 and GPT-6.3 Astra:** inside Claude Code and Codex, with the same system prompt and the same 73 tools in place of the agents' own.
- **The editor:** `denkocut mcp` on a Windows laptop, which also did all the rendering.

## Reading a log

| Column | What it holds |
|---|---|
| Time | Minutes and seconds since the prompt was sent |
| Call | The tool call's number in the run |
| What the model did | The tool and its inputs, cut at 300 characters. A row starting *says:* is a message the model wrote to the person. Thinking is not shown |
| Refused | The editor's error when it refused the call |
| The model's stated reason | The `reason` the model gave with the call. DenkoCut keeps it with the change |

Two things differ between the logs:

- **Messages.** Qwen4, Qwen3.8 and GLM wrote a message between groups of calls. Gemma 4, Claude Opus 5.5 and GPT-6.3 Astra wrote few, so their logs are mostly calls and reasons.
- **Batches.** Claude Code sends many calls in one reply, and Codex makes several calls from one script, so their calls share a time.

Folders from the test computer are written as `C:\benchmark`, and `[…]` marks where a message or reason was shortened.
