// SPDX-License-Identifier: AGPL-3.0-only
//! One text for every way in: the Claude Code skill, `denkocut --help`, the
//! MCP server's instructions and the desktop app's built-in agent.

const SKILL: &str = include_str!("../../../plugins/denkocut/skills/denkocut/SKILL.md");

pub fn text() -> &'static str {
    strip_frontmatter(SKILL)
}

/// Drops the Commands table's "Main inputs" column, which says again what
/// each tool's schema already holds.
pub fn for_tools() -> String {
    let mut out = String::new();
    let mut in_commands = false;
    for line in text().lines() {
        if line.starts_with("## ") {
            in_commands = line == "## Commands";
        }
        if in_commands && line.starts_with('|') {
            let row = line.trim_end().trim_end_matches('|');
            let kept = row.rsplit_once('|').map_or(row, |(kept, _)| kept);
            out.push_str(kept);
            out.push_str("|\n");
        } else if !(in_commands && line.contains("--help` lists every input")) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

fn strip_frontmatter(text: &str) -> &str {
    let mut consumed = 0;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        consumed += line.len();
        let fence = line.trim_end() == "---";
        if i == 0 && !fence {
            break;
        }
        if i > 0 && fence {
            return text[consumed..].trim();
        }
    }
    text.trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_has_no_frontmatter() {
        assert!(text().starts_with("# DenkoCut"));
    }

    #[test]
    fn an_agent_with_tools_gets_the_commands_without_their_inputs() {
        let guide = for_tools();
        assert!(guide.contains("| Command | What it does |\n|---|---|\n"));
        assert!(guide.contains("| `doctor` | Checks that FFmpeg"));
        assert!(!guide.contains("Main inputs"));
        assert!(!guide.contains("`--new` starts an empty project"));
        assert!(!guide.contains("--help` lists every input"));
        assert!(guide.starts_with("# DenkoCut"));
        assert!(guide.contains("## Over MCP"));
        assert!(guide.contains("## Workflow"));
        assert!(guide.len() < text().len());
    }

    #[test]
    fn frontmatter_is_stripped_for_lf_and_crlf() {
        let lf = SKILL.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        for text in [&lf, &crlf] {
            let body = strip_frontmatter(text);
            assert!(body.starts_with("# DenkoCut"), "{body:.40}");
            assert!(!body.contains("name: denkocut"));
        }
    }
}
