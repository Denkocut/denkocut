use std::ops::Range;
use std::sync::OnceLock;

use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

use crate::look::Color;
use crate::Error;

/// Languages the bundled grammars don't have, read with one that's close.
const CLOSE: [(&str, &str); 6] = [
    ("ts", "js"),
    ("tsx", "js"),
    ("typescript", "js"),
    ("jsx", "js"),
    ("shell", "sh"),
    ("zsh", "sh"),
];

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Which colour each kind of word takes, the first match from the innermost
/// scope out; the rest stay the text's own colour.
fn kinds() -> &'static [(Scope, Kind)] {
    static KINDS: OnceLock<Vec<(Scope, Kind)>> = OnceLock::new();
    KINDS.get_or_init(|| {
        [
            ("comment", Kind::Comment),
            ("string", Kind::Text),
            ("constant.numeric", Kind::Number),
            ("constant.language", Kind::Number),
            ("constant.character", Kind::Text),
            ("keyword", Kind::Keyword),
            ("storage", Kind::Keyword),
            ("entity.name.tag", Kind::Keyword),
            ("entity.other.attribute-name", Kind::Function),
            ("support.type", Kind::Function),
            ("support.constant", Kind::Number),
            ("entity.name.function", Kind::Function),
            ("support.function", Kind::Function),
            ("variable.function", Kind::Function),
        ]
        .into_iter()
        .filter_map(|(name, kind)| Scope::new(name).ok().map(|s| (s, kind)))
        .collect()
    })
}

#[derive(Clone, Copy)]
enum Kind {
    Comment,
    Text,
    Number,
    Keyword,
    Function,
}

impl Kind {
    fn color(self, ink: Color, accent: Color) -> Color {
        match self {
            Kind::Keyword => accent,
            Kind::Text => accent.mix(ink, 0.45),
            Kind::Number => accent.mix(ink, 0.25),
            Kind::Function => ink.mix(accent, 0.3),
            Kind::Comment => ink.fade(0.45),
        }
    }
}

/// The byte ranges of `code` to colour, with their colours, read as `lang`
/// ("rust", "py", "js", "sh"...).
/// `ink` is the text's own colour, so code on a dark panel in a light look
/// stays light.
pub(crate) fn inks(
    code: &str,
    lang: &str,
    ink: Color,
    accent: Color,
) -> Result<Vec<(Range<usize>, Color)>, Error> {
    let set = syntaxes();
    let lang = lang.trim().to_ascii_lowercase();
    let token = CLOSE
        .iter()
        .find(|(name, _)| *name == lang)
        .map_or(lang.as_str(), |(_, close)| close);
    let syntax = set.find_syntax_by_token(token).ok_or_else(|| {
        Error::Invalid(format!(
            "lang \"{lang}\" isn't one this can colour: try rust, py, js, ts, go, java, c, cpp, cs, rb, php, sh, sql, json, yaml, html or css"
        ))
    })?;
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    if syntax.name == "CSS" && !code.contains('{') {
        // A declaration on its own ("cursor: pointer;") would read as a selector.
        let rule = "a{\n";
        if let Ok(ops) = state.parse_line(rule, set) {
            for (_, op) in ScopeRangeIterator::new(&ops, rule) {
                let _ = stack.apply(op);
            }
        }
    }
    let mut out: Vec<(Range<usize>, Color)> = Vec::new();
    let mut start = 0;
    for line in LinesWithEndings::from(code) {
        let ops = state
            .parse_line(line, set)
            .map_err(|e| Error::Invalid(format!("couldn't read this code: {e}")))?;
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            if stack.apply(op).is_err() {
                continue;
            }
            if range.is_empty() || line[range.clone()].trim().is_empty() {
                continue;
            }
            let kind = stack.as_slice().iter().rev().find_map(|scope| {
                kinds()
                    .iter()
                    .find(|(prefix, _)| prefix.is_prefix_of(*scope))
                    .map(|(_, kind)| *kind)
            });
            if let Some(kind) = kind {
                out.push((
                    start + range.start..start + range.end,
                    kind.color(ink, accent),
                ));
            }
        }
        start += line.len();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_strings_and_comments_take_the_looks_colours() {
        let look = crate::Look::built_in("editorial").unwrap();
        let code = "fn main() {\n    // greet\n    let s = \"hi\";\n}\n";
        let found = inks(code, "rust", look.ink, look.accent).unwrap();
        let color_of = |word: &str| {
            let at = code.find(word).unwrap();
            found.iter().find(|(r, _)| r.contains(&at)).map(|(_, c)| *c)
        };
        assert_eq!(color_of("fn"), Some(look.accent));
        assert_eq!(color_of("let"), Some(look.accent));
        assert_eq!(color_of("greet"), Some(look.ink.fade(0.45)));
        assert_eq!(color_of("hi"), Some(look.accent.mix(look.ink, 0.45)));
        assert!(
            inks("const x = 1", "ts", look.ink, look.accent).is_ok(),
            "read as JavaScript"
        );
        let e = inks("x", "klingon", look.ink, look.accent)
            .unwrap_err()
            .to_string();
        assert!(e.contains("\"klingon\" isn't one"), "{e}");
    }

    #[test]
    fn markup_and_style_sheets_are_coloured_too() {
        let look = crate::Look::built_in("editorial").unwrap();
        let color_in = |code: &str, lang: &str, word: &str| {
            let at = code.find(word).unwrap();
            let found = inks(code, lang, look.ink, look.accent).unwrap();
            found.iter().find(|(r, _)| r.contains(&at)).map(|(_, c)| *c)
        };
        let html = "<button class=\"button\">";
        assert_eq!(color_in(html, "html", "button"), Some(look.accent));
        assert_eq!(
            color_in(html, "html", "class"),
            Some(look.ink.mix(look.accent, 0.3))
        );
        let rule = ".button {\n  cursor: pointer;\n}";
        assert_eq!(
            color_in(rule, "css", "cursor"),
            Some(look.ink.mix(look.accent, 0.3))
        );
        assert_eq!(
            color_in(rule, "css", "pointer"),
            Some(look.accent.mix(look.ink, 0.25))
        );
        let lone = "cursor: pointer;";
        assert_eq!(
            color_in(lone, "css", "cursor"),
            color_in(rule, "css", "cursor"),
            "a declaration on its own reads as one inside a rule"
        );
        assert_eq!(
            color_in(lone, "css", "pointer"),
            color_in(rule, "css", "pointer")
        );
    }
}
